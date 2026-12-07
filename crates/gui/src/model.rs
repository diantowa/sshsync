//! The data behind every view: the topology, keys on disk, this device's
//! location, and undo/redo. Every change is saved right away.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use sshsync_core::key::{self, KeyInfo};
use sshsync_core::location::{self, Location};
use sshsync_core::paths;
use sshsync_core::topology::{Host, KeyPolicy, OUTSIDE, Topology, valid_alias};

/// Edits with the same tag within this window are one undo step.
const COALESCE: Duration = Duration::from_millis(700);

pub struct Model {
    pub topo: Topology,
    pub ssh_dir: PathBuf,
    path: PathBuf,
    pub keys: Vec<KeyInfo>,
    pub key_error: Option<String>,
    /// Location set by hand ("I'm here"); `None` = detect.
    pub manual_at: Option<String>,
    pub location: Location,
    /// This device's id in `[device.*]`.
    pub device: String,
    /// Why the last change could not be saved, if it could not.
    pub problem: Option<String>,
    undo: Vec<Topology>,
    redo: Vec<Topology>,
    last: Option<(String, Instant)>,
    /// Snapshot taken when a live change (a drag) started.
    pending: Option<Topology>,
}

impl Model {
    pub fn open() -> Result<Self, String> {
        let ssh_dir = paths::ssh_dir().map_err(|e| e.to_string())?;
        let path = paths::topology_file(&ssh_dir);
        let topo = Topology::load(&path).map_err(|e| e.to_string())?;
        let manual_at = std::env::var("SSHSYNC_AT").ok().filter(|s| !s.is_empty());
        let mut m = Model {
            location: location::resolve(&topo, None, &[]),
            topo,
            ssh_dir,
            path,
            keys: Vec::new(),
            key_error: None,
            manual_at,
            device: device_id(),
            problem: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last: None,
            pending: None,
        };
        m.refresh_location();
        m.reload_keys();
        Ok(m)
    }

    /// Network id the routes are computed from.
    pub fn at(&self) -> Option<&str> {
        self.location.at()
    }

    pub fn refresh_location(&mut self) {
        let ips = location::local_ips();
        self.location = location::resolve(&self.topo, self.manual_at.as_deref(), &ips);
    }

    pub fn reload_keys(&mut self) {
        match key::list(&self.ssh_dir) {
            Ok(k) => {
                self.keys = k;
                self.key_error = None;
            }
            Err(e) => self.key_error = Some(e.to_string()),
        }
    }

    pub fn key_info(&self, name: &str) -> Option<&KeyInfo> {
        self.keys.iter().find(|k| k.name == name)
    }

    /// Every key name: on disk or only in a policy.
    pub fn key_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.keys.iter().map(|k| k.name.clone()).collect();
        for k in self.topo.keys.keys() {
            if !v.contains(k) {
                v.push(k.clone());
            }
        }
        v
    }

    /// Change the topology as one undo step (or part of the previous one if
    /// `tag` matches and it was moments ago), then save.
    pub fn edit(&mut self, tag: &str, f: impl FnOnce(&mut Topology)) {
        let before = self.topo.clone();
        f(&mut self.topo);
        if self.topo == before {
            return;
        }
        let now = Instant::now();
        let merge = !tag.is_empty()
            && self
                .last
                .as_ref()
                .is_some_and(|(t, at)| t == tag && now.duration_since(*at) < COALESCE);
        if !merge {
            self.undo.push(before);
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
        }
        self.last = Some((tag.to_string(), now));
        self.redo.clear();
        self.persist();
    }

    /// Mutable access for a live change (dragging). Call [`Model::commit`] when done.
    pub fn preview(&mut self) -> &mut Topology {
        if self.pending.is_none() {
            self.pending = Some(self.topo.clone());
        }
        &mut self.topo
    }

    pub fn commit(&mut self) {
        if let Some(before) = self.pending.take()
            && before != self.topo
        {
            self.undo.push(before);
            self.redo.clear();
            self.last = None;
            self.persist();
        }
    }

    pub fn undo(&mut self) -> bool {
        self.commit();
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.topo, prev));
        self.last = None;
        self.persist();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.topo, next));
        self.last = None;
        self.persist();
        true
    }

    fn persist(&mut self) {
        self.problem = match self.topo.validate().first() {
            Some(issue) => Some(issue.to_string()),
            None => self.topo.save(&self.path).err().map(|e| e.to_string()),
        };
        self.refresh_location();
    }

    /// Make sure this device has a `[device.*]` entry.
    pub fn ensure_device(t: &mut Topology, device: &str) {
        t.devices.entry(device.to_string()).or_default();
    }
}

/// This machine's device id, from its computer name. WSL counts as its own device.
fn device_id() -> String {
    let raw = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .unwrap_or_default();
    let mut id: String = raw
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if id.is_empty() || !valid_alias(&id) {
        id = "this-device".into();
    }
    if paths::is_wsl() {
        id.push_str("-wsl");
    }
    id
}

/// A free alias based on `base`.
pub fn unique_alias(t: &Topology, base: &str) -> String {
    let mut base: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect();
    if base.is_empty() || !valid_alias(&base) {
        base = "host".into();
    }
    if !t.hosts.contains_key(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|a| !t.hosts.contains_key(a))
        .unwrap()
}

pub fn unique_net_id(t: &Topology) -> String {
    (1..)
        .map(|n| {
            if n == 1 {
                "network".to_string()
            } else {
                format!("network-{n}")
            }
        })
        .find(|id| !t.nets.contains_key(id) && id != OUTSIDE)
        .unwrap()
}

/// Rename a host and every reference to it.
pub fn rename_host(t: &mut Topology, old: &str, new: &str) {
    let Some(h) = t.hosts.remove(old) else { return };
    t.hosts.insert(new.to_string(), h);
    for h in t.hosts.values_mut() {
        if h.jump.as_deref() == Some(old) {
            h.jump = Some(new.to_string());
        }
    }
    for k in t.keys.values_mut() {
        if k.hosts.remove(old) {
            k.hosts.insert(new.to_string());
        }
    }
}

pub fn delete_host(t: &mut Topology, alias: &str) {
    t.hosts.remove(alias);
    for h in t.hosts.values_mut() {
        if h.jump.as_deref() == Some(alias) {
            h.jump = None;
        }
    }
    for k in t.keys.values_mut() {
        k.hosts.remove(alias);
    }
}

pub fn delete_net(t: &mut Topology, id: &str) {
    t.nets.remove(id);
    for h in t.hosts.values_mut() {
        if h.net.as_deref() == Some(id) {
            h.net = None;
        }
    }
}

pub fn duplicate_host(t: &mut Topology, alias: &str) -> Option<String> {
    let mut h: Host = t.hosts.get(alias)?.clone();
    let new = unique_alias(t, &format!("{alias}-copy"));
    if let Some([x, y]) = h.pos {
        h.pos = Some([x + 30.0, y + 30.0]);
    }
    let key = h.key.clone();
    t.hosts.insert(new.clone(), h);
    if let Some(k) = key.and_then(|k| t.keys.get_mut(&k))
        && k.hosts.contains(alias)
    {
        k.hosts.insert(new.clone());
    }
    Some(new)
}

/// The policy for `key`, created with this device as its holder if missing.
pub fn policy<'a>(t: &'a mut Topology, key: &str, device: &str) -> &'a mut KeyPolicy {
    if !t.keys.contains_key(key) {
        Model::ensure_device(t, device);
        let mut p = KeyPolicy::default();
        p.devices.insert(device.to_string());
        t.keys.insert(key.to_string(), p);
    }
    t.keys.get_mut(key).unwrap()
}
