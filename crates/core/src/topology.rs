//! Topology: networks, hosts and jump routes. `ssh config` is generated from it.
//!
//! Lines on the GUI canvas are not stored: they are all derived from each host's
//! `jump` field and the current device location (network).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{Error, Result, fsx, key};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetKind {
    /// Local network: only reachable while we are inside it.
    #[default]
    Lan,
    /// VPN overlay (Tailscale etc.): reachable from anywhere.
    Tailscale,
    /// Public internet.
    Public,
}

impl FromStr for NetKind {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s {
            "lan" => Ok(Self::Lan),
            "tailscale" | "tailnet" => Ok(Self::Tailscale),
            "public" => Ok(Self::Public),
            _ => Err(format!(
                "unknown network kind: {s:?} (lan|tailscale|public)"
            )),
        }
    }
}

impl fmt::Display for NetKind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Lan => "lan",
            Self::Tailscale => "tailscale",
            Self::Public => "public",
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Net {
    #[serde(default)]
    pub kind: NetKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cidr: Option<String>,
    /// Box position & size on the canvas: `[x, y, w, h]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<[f32; 4]>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Host {
    pub hostname: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Key name in `.ssh` (e.g. `work` → `~/.ssh/work`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Host to go through (ProxyJump). One parent → a route is always a chain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jump: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<String>,
    /// Reachable from outside its network (e.g. a bastion with a public IP).
    #[serde(default, skip_serializing_if = "is_false")]
    pub exposed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forward: Vec<Forward>,
    /// Node position on the canvas, relative to its network box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f32; 2]>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// LocalForward, written like the `ssh -L` flag: `3389:localhost:3389` or `5432:5432`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Forward {
    pub local: u16,
    pub host: String,
    pub port: u16,
}

impl FromStr for Forward {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        let bad = || format!("invalid forward: {s:?} (e.g. 3389:localhost:3389)");
        let port = |p: &str| p.parse::<u16>().ok().filter(|p| *p != 0).ok_or_else(bad);
        let parts: Vec<&str> = s.split(':').collect();
        let (local, host, remote) = match parts.as_slice() {
            [l, r] => (*l, "localhost", *r),
            [l, h, r] if !h.is_empty() && !h.contains(char::is_whitespace) => (*l, *h, *r),
            _ => return Err(bad()),
        };
        Ok(Forward {
            local: port(local)?,
            host: host.to_string(),
            port: port(remote)?,
        })
    }
}

impl TryFrom<String> for Forward {
    type Error = String;
    fn try_from(s: String) -> std::result::Result<Self, String> {
        s.parse()
    }
}

impl From<Forward> for String {
    fn from(f: Forward) -> String {
        f.to_string()
    }
}

impl fmt::Display for Forward {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}:{}:{}", self.local, self.host, self.port)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub subject: String,
    pub msg: String,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.subject, self.msg)
    }
}

/// How to reach a host from the current location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    Direct,
    /// Through this host (ProxyJump).
    Via(String),
    Unreachable(String),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Topology {
    #[serde(default, rename = "net", skip_serializing_if = "BTreeMap::is_empty")]
    pub nets: BTreeMap<String, Net>,
    #[serde(default, rename = "host", skip_serializing_if = "BTreeMap::is_empty")]
    pub hosts: BTreeMap<String, Host>,
    /// A device you own (where you sit). Only devices may hold private keys.
    #[serde(default, rename = "device", skip_serializing_if = "BTreeMap::is_empty")]
    pub devices: BTreeMap<String, Device>,
    /// Per-key policy: which devices hold its private key,
    /// which hosts allow its public key.
    #[serde(default, rename = "key", skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, KeyPolicy>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Device {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// This device's age public key (`age1…`). Private keys are encrypted to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyPolicy {
    /// Devices holding the private key. Ideally one.
    #[serde(default)]
    pub devices: BTreeSet<String>,
    /// Hosts with the public key in `authorized_keys`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub hosts: BTreeSet<String>,
}

/// Special location id: outside every known network (cafe, hotspot).
pub const OUTSIDE: &str = "outside";

/// Parse `"10.0.0.0/16"` into address + prefix length.
pub fn parse_cidr(s: &str) -> Option<(IpAddr, u8)> {
    let (addr, prefix) = s.split_once('/')?;
    let ip: IpAddr = addr.trim().parse().ok()?;
    let prefix: u8 = prefix.trim().parse().ok()?;
    let max = if ip.is_ipv4() { 32 } else { 128 };
    (prefix <= max).then_some((ip, prefix))
}

/// `true` if `ip` is inside `cidr`. An invalid CIDR never matches.
pub fn cidr_contains(cidr: &str, ip: IpAddr) -> bool {
    let Some((net, p)) = parse_cidr(cidr) else {
        return false;
    };
    match (net, ip) {
        (IpAddr::V4(n), IpAddr::V4(i)) => {
            let m = u32::MAX.checked_shl(32 - u32::from(p)).unwrap_or(0);
            u32::from(n) & m == u32::from(i) & m
        }
        (IpAddr::V6(n), IpAddr::V6(i)) => {
            let m = u128::MAX.checked_shl(128 - u32::from(p)).unwrap_or(0);
            u128::from(n) & m == u128::from(i) & m
        }
        _ => false,
    }
}

/// Host/network name: used as-is as `Host <alias>` in ssh config.
pub fn valid_alias(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['-', '.'])
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn no_space(s: &str) -> bool {
    !s.is_empty() && !s.contains(char::is_whitespace)
}

impl Topology {
    /// Load the topology. A missing file = an empty topology.
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(s) => toml::from_str(&s).map_err(|e| Error::Store {
                path: path.into(),
                msg: e.to_string(),
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(Error::Io {
                path: path.into(),
                source,
            }),
        }
    }

    /// Save the topology. Rejected if invalid.
    pub fn save(&self, path: &Path) -> Result<()> {
        self.check()?;
        let s = toml::to_string_pretty(self).map_err(|e| Error::Store {
            path: path.into(),
            msg: e.to_string(),
        })?;
        if let Some(parent) = path.parent() {
            fsx::ensure_dir(parent)?;
        }
        fsx::write_atomic(path, s.as_bytes(), 0o600)
    }

    pub fn validate(&self) -> Vec<Issue> {
        let mut out = Vec::new();
        let mut bad = |subject: &str, msg: String| {
            out.push(Issue {
                subject: subject.to_string(),
                msg,
            })
        };

        for id in self.nets.keys() {
            if !valid_alias(id) {
                bad(id, "invalid network name".into());
            }
            if id == OUTSIDE {
                bad(
                    id,
                    format!("the name {OUTSIDE:?} is reserved for being outside every network"),
                );
            }
        }
        for (id, n) in &self.nets {
            if let Some(c) = &n.cidr
                && parse_cidr(c).is_none()
            {
                bad(id, format!("invalid CIDR: {c:?}"));
            }
        }
        for (alias, h) in &self.hosts {
            if !valid_alias(alias) {
                bad(alias, "invalid host name (letters, digits, - _ .)".into());
            }
            if !no_space(&h.hostname) {
                bad(alias, "HostName is empty or contains spaces".into());
            }
            if h.user.as_deref().is_some_and(|u| !no_space(u)) {
                bad(alias, "user is empty or contains spaces".into());
            }
            if h.port == Some(0) {
                bad(alias, "port 0 is invalid".into());
            }
            if let Some(k) = &h.key
                && key::validate_name(k).is_err()
            {
                bad(alias, format!("invalid key name: {k:?}"));
            }
            if let Some(n) = &h.net
                && !self.nets.contains_key(n)
            {
                bad(alias, format!("network {n:?} not found"));
            }
            if let Some(j) = &h.jump
                && !self.hosts.contains_key(j)
            {
                bad(alias, format!("jump host {j:?} not found"));
            }
        }
        for (id, d) in &self.devices {
            if !valid_alias(id) {
                bad(id, "invalid device name".into());
            }
            if d.recipient
                .as_deref()
                .is_some_and(|r| !r.starts_with("age1") || !no_space(r))
            {
                bad(id, "recipient must be an age public key (age1…)".into());
            }
        }
        for (name, k) in &self.keys {
            if key::validate_name(name).is_err() {
                bad(name, "invalid key name".into());
            }
            if k.devices.is_empty() {
                bad(name, "a key must be held by at least one device".into());
            }
            for d in k.devices.iter().filter(|d| !self.devices.contains_key(*d)) {
                bad(name, format!("device {d:?} not found"));
            }
            for h in k.hosts.iter().filter(|h| !self.hosts.contains_key(*h)) {
                bad(name, format!("host {h:?} not found"));
            }
        }
        // Loop: follow the jump chain; if it returns to the start host, that host is in a loop.
        for alias in self.hosts.keys() {
            let mut seen = BTreeSet::new();
            let mut cur = Some(alias.as_str());
            while let Some(c) = cur {
                if !seen.insert(c) {
                    if c == alias {
                        bad(alias, "jump chain forms a loop".into());
                    }
                    break;
                }
                cur = self.hosts.get(c).and_then(|h| h.jump.as_deref());
            }
        }
        out
    }

    pub fn check(&self) -> Result<()> {
        let issues = self.validate();
        if issues.is_empty() {
            return Ok(());
        }
        let list: Vec<String> = issues.iter().map(ToString::to_string).collect();
        Err(Error::Invalid(list.join("; ")))
    }

    /// The LAN network containing one of `ips`; longest prefix wins.
    /// Tailscale and public don't count: their IPs are the same wherever you are.
    pub fn locate(&self, ips: &[IpAddr]) -> Option<(&str, IpAddr)> {
        self.nets
            .iter()
            .filter(|(_, n)| n.kind == NetKind::Lan)
            .filter_map(|(id, n)| {
                let cidr = n.cidr.as_deref()?;
                let (_, prefix) = parse_cidr(cidr)?;
                let ip = ips.iter().find(|ip| cidr_contains(cidr, **ip))?;
                Some((prefix, id.as_str(), *ip))
            })
            .max_by_key(|(prefix, ..)| *prefix)
            .map(|(_, id, ip)| (id, ip))
    }

    /// `true` if some LAN network has a CIDR, so the location can be detected.
    pub fn detectable(&self) -> bool {
        self.nets
            .values()
            .any(|n| n.kind == NetKind::Lan && n.cidr.is_some())
    }

    /// Security warnings (not errors): keys spread across many devices,
    /// or hosts using a key whose public key is not allowed there yet.
    pub fn audit(&self) -> Vec<Issue> {
        let mut out = Vec::new();
        for (name, k) in &self.keys {
            if k.devices.len() > 1 {
                out.push(Issue {
                    subject: name.clone(),
                    msg: format!(
                        "held by {} devices; if one is lost, {} hosts must be revoked. Safer: one key per device",
                        k.devices.len(),
                        k.hosts.len()
                    ),
                });
            }
        }
        for (alias, h) in &self.hosts {
            if let Some(name) = &h.key
                && let Some(k) = self.keys.get(name)
                && !k.hosts.contains(alias)
            {
                out.push(Issue {
                    subject: alias.clone(),
                    msg: format!(
                        "uses key {name}, but its public key is not allowed on this host yet"
                    ),
                });
            }
        }
        out
    }

    /// If `device` is lost: keys to rotate and hosts to revoke.
    pub fn lost_device(&self, device: &str) -> (Vec<&str>, BTreeSet<&str>) {
        let keys: Vec<&str> = self
            .keys
            .iter()
            .filter(|(_, k)| k.devices.contains(device))
            .map(|(n, _)| n.as_str())
            .collect();
        let hosts = keys
            .iter()
            .flat_map(|n| self.keys[*n].hosts.iter().map(String::as_str))
            .collect();
        (keys, hosts)
    }

    /// Hosts using `alias` as their jump.
    pub fn dependents(&self, alias: &str) -> Vec<&str> {
        self.hosts
            .iter()
            .filter(|(_, h)| h.jump.as_deref() == Some(alias))
            .map(|(a, _)| a.as_str())
            .collect()
    }

    /// How to reach `alias` from network `at` (`None` = unknown location,
    /// every host is assumed reachable as configured).
    ///
    /// - Host in the same network as the location: direct, jump ignored.
    /// - Host with a jump: through that jump, if the jump itself is reachable.
    /// - Host in another LAN with no jump and not `exposed`: unreachable.
    pub fn reach(&self, alias: &str, at: Option<&str>) -> Reach {
        self.reach_n(alias, at, 0)
    }

    fn reach_n(&self, alias: &str, at: Option<&str>, depth: usize) -> Reach {
        let Some(h) = self.hosts.get(alias) else {
            return Reach::Unreachable(format!("host {alias} not found"));
        };
        if depth > self.hosts.len() {
            return Reach::Unreachable("jump chain forms a loop".into());
        }
        if at.is_some() && h.net.as_deref() == at {
            return Reach::Direct;
        }
        if let Some(j) = &h.jump {
            return match self.reach_n(j, at, depth + 1) {
                Reach::Unreachable(why) => Reach::Unreachable(format!("via {j}: {why}")),
                _ => Reach::Via(j.clone()),
            };
        }
        match (h.net.as_deref(), at) {
            (Some(n), Some(_))
                if !h.exposed && self.nets.get(n).is_some_and(|n| n.kind == NetKind::Lan) =>
            {
                Reach::Unreachable(format!("is in LAN {n} and has no jump"))
            }
            _ => Reach::Direct,
        }
    }

    /// Hop chain from this device to `alias` (including `alias`).
    pub fn route(&self, alias: &str, at: Option<&str>) -> std::result::Result<Vec<String>, String> {
        let mut chain = vec![alias.to_string()];
        let mut cur = alias.to_string();
        loop {
            match self.reach(&cur, at) {
                Reach::Direct => break,
                Reach::Via(j) => {
                    chain.insert(0, j.clone());
                    cur = j;
                }
                Reach::Unreachable(why) => return Err(why),
            }
        }
        Ok(chain)
    }

    /// Contents of `config.d/sshsync.conf` for location `at`.
    pub fn render(&self, at: Option<&str>) -> String {
        let mut s = String::from(
            "# Generated by sshsync. Do not edit by hand: changes will be overwritten.\n\
             # Change it with `sshsync host ...`, then run `sshsync apply`.\n",
        );
        if let Some(at) = at {
            s += &format!("# Location: {at}\n");
        }
        for (alias, h) in &self.hosts {
            s.push('\n');
            let reach = self.reach(alias, at);
            if let Reach::Unreachable(why) = &reach {
                s += &format!("# {alias}: skipped, {why}\n");
                continue;
            }
            let mut kv = |k: &str, v: &str| s += &format!("    {k} {v}\n");
            kv("Host", alias);
            kv("HostName", &h.hostname);
            if let Some(u) = &h.user {
                kv("User", u);
            }
            if let Some(p) = h.port {
                kv("Port", &p.to_string());
            }
            if let Some(k) = &h.key {
                kv("IdentityFile", &format!("~/.ssh/{k}"));
                kv("IdentitiesOnly", "yes");
            }
            if let Reach::Via(j) = &reach {
                kv("ProxyJump", j);
            }
            for f in &h.forward {
                kv(
                    "LocalForward",
                    &format!("{} {}:{}", f.local, f.host, f.port),
                );
            }
        }
        // `Host` lines are not indented.
        s.replace("    Host ", "Host ")
    }

    /// Write `<ssh_dir>/config.d/sshsync.conf` and make sure `config` includes it.
    pub fn apply(&self, ssh_dir: &Path, at: Option<&str>) -> Result<Applied> {
        self.check()?;
        if let Some(at) = at
            && at != OUTSIDE
            && !self.nets.contains_key(at)
        {
            return Err(Error::Invalid(format!(
                "location {at:?} is not a known network"
            )));
        }
        fsx::ensure_dir(ssh_dir)?;
        let conf_dir = ssh_dir.join("config.d");
        fsx::ensure_dir(&conf_dir)?;
        let conf = conf_dir.join("sshsync.conf");
        fsx::write_atomic(&conf, self.render(at).as_bytes(), 0o600)?;
        let include_added = ensure_include(&ssh_dir.join("config"))?;
        let skipped = self
            .hosts
            .keys()
            .filter(|a| matches!(self.reach(a, at), Reach::Unreachable(_)))
            .cloned()
            .collect();
        Ok(Applied {
            conf,
            include_added,
            skipped,
        })
    }
}

#[derive(Debug)]
pub struct Applied {
    pub conf: PathBuf,
    /// `true` if the `Include` line was just added to `~/.ssh/config`.
    pub include_added: bool,
    pub skipped: Vec<String>,
}

pub const INCLUDE_LINE: &str = "Include config.d/*.conf";

/// Add `Include config.d/*.conf` at the very top of `config` (an Include below
/// a `Host` block only applies to that host). A backup is made once.
fn ensure_include(config: &Path) -> Result<bool> {
    let cur = match fs::read_to_string(config) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(source) => {
            return Err(Error::Io {
                path: config.into(),
                source,
            });
        }
    };
    let has = cur.lines().any(|l| {
        let l = l.trim();
        l.get(..7)
            .is_some_and(|w| w.eq_ignore_ascii_case("include"))
            && l.contains("config.d/")
    });
    if has {
        return Ok(false);
    }
    if !cur.is_empty() {
        let bak = config.with_file_name("config.sshsync-bak");
        if !bak.exists() {
            fs::copy(config, &bak).map_err(|source| Error::Io { path: bak, source })?;
        }
    }
    let new = format!("# Added by sshsync\n{INCLUDE_LINE}\n\n{cur}");
    fsx::write_atomic(config, new.as_bytes(), 0o600)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mockup scenario: the office is only reachable through the bastion.
    fn sample() -> Topology {
        let toml = r#"
[net.home]
kind = "lan"
cidr = "192.168.1.0/24"

[net.office]
kind = "lan"
cidr = "10.0.0.0/16"

[net.tailnet]
kind = "tailscale"

[host.nas]
hostname = "192.168.1.10"
user = "admin"
key = "personal"
net = "home"

[host.bastion]
hostname = "203.0.113.10"
user = "debi"
key = "work"
net = "office"
exposed = true

[host.pc-kantor]
hostname = "10.0.5.23"
user = "wahyu"
key = "work"
jump = "bastion"
net = "office"
forward = ["3389:localhost:3389"]
pos = [20.0, 212.0]

[host.vps-sg]
hostname = "100.101.2.3"
net = "tailnet"
"#;
        toml::from_str(toml).unwrap()
    }

    #[test]
    fn roundtrip() {
        let t = sample();
        let back: Topology = toml::from_str(&toml::to_string_pretty(&t).unwrap()).unwrap();
        assert_eq!(t, back);
        assert!(t.validate().is_empty());
    }

    #[test]
    fn routes_depend_on_location() {
        let t = sample();
        // From home: office via bastion, NAS direct.
        assert_eq!(
            t.route("pc-kantor", Some("home")).unwrap(),
            ["bastion", "pc-kantor"]
        );
        assert_eq!(t.reach("nas", Some("home")), Reach::Direct);
        assert_eq!(t.reach("vps-sg", Some("home")), Reach::Direct);
        // From the office: direct, home NAS unreachable.
        assert_eq!(t.reach("pc-kantor", Some("office")), Reach::Direct);
        assert!(matches!(
            t.reach("nas", Some("office")),
            Reach::Unreachable(_)
        ));
        // Unknown location: use the configuration as-is.
        assert_eq!(t.reach("pc-kantor", None), Reach::Via("bastion".into()));
        assert_eq!(t.reach("nas", None), Reach::Direct);
    }

    #[test]
    fn render_config() {
        let out = sample().render(Some("home"));
        assert!(out.contains(
            "Host pc-kantor\n    HostName 10.0.5.23\n    User wahyu\n    \
             IdentityFile ~/.ssh/work\n    IdentitiesOnly yes\n    ProxyJump bastion\n    \
             LocalForward 3389 localhost:3389\n"
        ));
        let office = sample().render(Some("office"));
        assert!(!office.contains("ProxyJump"));
        assert!(office.contains("# nas: skipped"));
        assert!(!office.contains("Host nas"));
    }

    #[test]
    fn rejects_loops_and_dangling_refs() {
        let mut t = sample();
        t.hosts.get_mut("bastion").unwrap().jump = Some("pc-kantor".into());
        let issues = t.validate();
        assert_eq!(
            issues.iter().filter(|i| i.msg.contains("loop")).count(),
            2,
            "{issues:?}"
        );
        assert!(matches!(
            t.reach("pc-kantor", Some("home")),
            Reach::Unreachable(_)
        ));

        let mut t = sample();
        t.hosts.get_mut("nas").unwrap().jump = Some("ghost".into());
        t.hosts.get_mut("vps-sg").unwrap().net = Some("mars".into());
        t.hosts.get_mut("bastion").unwrap().hostname = "a b".into();
        assert_eq!(t.validate().len(), 3);
        assert!(t.check().is_err());
    }

    #[test]
    fn forward_parse() {
        assert_eq!(
            "5432:5432".parse::<Forward>().unwrap().to_string(),
            "5432:localhost:5432"
        );
        for bad in ["", "1", "0:1", "a:b", "1:2:3:4", "1::2"] {
            assert!(bad.parse::<Forward>().is_err(), "{bad}");
        }
    }

    #[test]
    fn apply_writes_conf_and_include_once() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        fs::write(dir.join("config"), "Host github.com\n    User git\n").unwrap();
        let t = sample();

        let a = t.apply(dir, Some("home")).unwrap();
        assert!(a.include_added);
        assert!(a.skipped.is_empty());
        let cfg = fs::read_to_string(dir.join("config")).unwrap();
        assert!(cfg.starts_with("# Added by sshsync\nInclude config.d/*.conf\n"));
        assert!(cfg.ends_with("Host github.com\n    User git\n"));
        assert!(dir.join("config.sshsync-bak").exists());
        assert!(
            fs::read_to_string(&a.conf)
                .unwrap()
                .contains("ProxyJump bastion")
        );

        let b = t.apply(dir, Some("office")).unwrap();
        assert!(!b.include_added);
        assert_eq!(b.skipped, ["nas"]);
        assert_eq!(fs::read_to_string(dir.join("config")).unwrap(), cfg);
        assert!(t.apply(dir, Some("mars")).is_err());
    }

    #[test]
    fn save_load() {
        let tmp = tempfile::tempdir().unwrap();
        let path = crate::paths::topology_file(tmp.path());
        assert_eq!(Topology::load(&path).unwrap(), Topology::default());
        sample().save(&path).unwrap();
        assert_eq!(Topology::load(&path).unwrap(), sample());
    }

    #[test]
    fn cidr_math() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        assert!(cidr_contains("192.168.1.0/24", ip("192.168.1.23")));
        assert!(!cidr_contains("192.168.1.0/24", ip("192.168.2.1")));
        assert!(cidr_contains("0.0.0.0/0", ip("8.8.8.8")));
        assert!(cidr_contains("10.0.0.0/8", ip("10.255.0.1")));
        assert!(cidr_contains("fd00::/8", ip("fd12::1")));
        assert!(!cidr_contains("10.0.0.0/8", ip("fd12::1")));
        assert!(parse_cidr("10.0.0.0/33").is_none());
        assert!(parse_cidr("nope").is_none());
    }

    #[test]
    fn locate_picks_longest_lan_prefix() {
        let mut t = sample();
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        assert_eq!(t.locate(&[ip("10.0.5.9")]).map(|l| l.0), Some("office"));
        assert_eq!(
            t.locate(&[ip("172.16.0.1"), ip("192.168.1.5")])
                .map(|l| l.0),
            Some("home")
        );
        assert_eq!(t.locate(&[ip("8.8.8.8")]), None);
        // A more specific subnet inside the office wins.
        t.nets.insert(
            "lab".into(),
            Net {
                cidr: Some("10.0.5.0/24".into()),
                ..Net::default()
            },
        );
        assert_eq!(t.locate(&[ip("10.0.5.9")]).map(|l| l.0), Some("lab"));
        // Tailnet IPs do not determine location.
        t.nets.insert(
            "ts".into(),
            Net {
                kind: NetKind::Tailscale,
                cidr: Some("100.64.0.0/10".into()),
                ..Net::default()
            },
        );
        assert_eq!(t.locate(&[ip("100.90.1.1")]), None);
    }

    #[test]
    fn outside_is_a_location() {
        let t = sample();
        assert!(matches!(t.reach("pc-kantor", Some(OUTSIDE)), Reach::Via(_)));
        assert!(matches!(
            t.reach("nas", Some(OUTSIDE)),
            Reach::Unreachable(_)
        ));
        let dir = tempfile::tempdir().unwrap();
        t.apply(dir.path(), Some(OUTSIDE)).unwrap();
        let mut bad = t.clone();
        bad.nets.insert(OUTSIDE.into(), Net::default());
        bad.nets.get_mut("home").unwrap().cidr = Some("192.168.1.0".into());
        assert_eq!(bad.validate().len(), 2);
    }

    #[test]
    fn key_policy_and_audit() {
        let mut t = sample();
        let toml = r#"
[device.laptop]
recipient = "age1qy8k3m"
[device.pc-office]

[key.work]
devices = ["laptop", "pc-office"]
hosts = ["bastion"]
"#;
        let extra: Topology = toml::from_str(toml).unwrap();
        t.devices = extra.devices;
        t.keys = extra.keys;
        assert!(t.validate().is_empty(), "{:?}", t.validate());

        let audit = t.audit();
        assert!(audit.iter().any(|i| i.subject == "work"));
        assert!(audit.iter().any(|i| i.subject == "pc-kantor"));
        assert!(!audit.iter().any(|i| i.subject == "bastion"));

        let (keys, hosts) = t.lost_device("pc-office");
        assert_eq!(keys, ["work"]);
        assert_eq!(hosts.into_iter().collect::<Vec<_>>(), ["bastion"]);

        t.keys.get_mut("work").unwrap().devices.clear();
        t.keys.get_mut("work").unwrap().hosts.insert("ghost".into());
        t.devices.get_mut("laptop").unwrap().recipient = Some("nope".into());
        assert_eq!(t.validate().len(), 3);

        let round: Topology = toml::from_str(&toml::to_string(&t).unwrap()).unwrap();
        assert_eq!(round, t);
    }
}
