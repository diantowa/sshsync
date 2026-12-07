//! The window: sidebar | workspace (Node, List or Credentials) | inspector.
//! State, actions and event handling live here; each panel renders in its own module.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::time::Duration;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, KeyBinding, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, ScrollWheelEvent, Subscription, Window, actions, anchored,
    deferred, div, prelude::*, px,
};
use sshsync_core::key::{self, NewKey};
use sshsync_core::paths;
use sshsync_core::topology::{
    Host, NetKind, OUTSIDE, Topology, cidr_contains, parse_cidr, valid_alias,
};

use crate::input::{InputEvent, TextInput};
use crate::model::{self, Model};
use crate::theme::*;

actions!(sshsync, [Undo, Redo, DeleteSelection, Dismiss]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-z", Undo, None),
        KeyBinding::new("cmd-z", Undo, None),
        KeyBinding::new("ctrl-shift-z", Redo, None),
        KeyBinding::new("cmd-shift-z", Redo, None),
        KeyBinding::new("ctrl-y", Redo, None),
        KeyBinding::new("delete", DeleteSelection, Some("SshSync")),
        KeyBinding::new("cmd-backspace", DeleteSelection, Some("SshSync")),
        KeyBinding::new("escape", Dismiss, None),
    ]);
}

pub const SIDEBAR_W: f32 = 260.;
pub const INSPECTOR_W: f32 = 340.;
pub const NODE_W: f32 = 210.;
pub const NODE_H: f32 = 76.;
const SLOT_W: f32 = 236.;
const SLOT_H: f32 = 100.;
const NET_PAD: f32 = 20.;
const NET_TOP: f32 = 52.;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Sel {
    None,
    Host(String),
    Net(String),
    Key(String),
    NewKey,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Node,
    List,
    Creds,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HostTab {
    Network,
    Credentials,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Field {
    Search,
    HostName,
    HostAddr,
    HostUser,
    HostPort,
    NetLabel,
    NetCidr,
    KeyName,
    KeyPass,
    KeyComment,
    QuickLogin,
    QuickPort,
}

pub enum Drag {
    Host {
        alias: String,
        start: Point<Pixels>,
        orig: [f32; 2],
        moved: bool,
    },
    Net {
        id: String,
        start: Point<Pixels>,
        orig: [f32; 4],
        members: Vec<(String, [f32; 2])>,
    },
    Pan {
        start: Point<Pixels>,
        orig: (f32, f32),
        moved: bool,
    },
}

pub struct Menu {
    pub pos: Point<Pixels>,
    pub alias: String,
}

/// Where nets and hosts sit on the canvas, in canvas units.
pub struct Layout {
    pub nets: Vec<(String, [f32; 4])>,
    pub hosts: BTreeMap<String, [f32; 2]>,
}

pub struct SshSync {
    pub model: Model,
    pub focus: FocusHandle,
    pub page: Page,
    pub sel: Sel,
    pub tab: HostTab,
    pub pan: (f32, f32),
    pub zoom: f32,
    pub drag: Option<Drag>,
    pub menu: Option<Menu>,
    pub quick_open: bool,
    pub creds_open: bool,
    pub folded: HashSet<String>,
    pub fields: HashMap<Field, Entity<TextInput>>,
    pub field_err: HashMap<Field, String>,
    field_subs: HashMap<Field, Subscription>,
    pub query: String,
    pub toast: Option<(String, bool, u64)>,
    toast_seq: u64,
    pub confirm_remove: Option<String>,
    pub update: crate::updater::Upd,
}

impl SshSync {
    pub fn new(model: Model, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        let mut this = SshSync {
            model,
            focus,
            page: Page::Node,
            sel: Sel::None,
            tab: HostTab::Network,
            pan: (40., 70.),
            zoom: 1.,
            drag: None,
            menu: None,
            quick_open: false,
            creds_open: false,
            folded: HashSet::new(),
            fields: HashMap::new(),
            field_err: HashMap::new(),
            field_subs: HashMap::new(),
            query: String::new(),
            toast: None,
            toast_seq: 0,
            confirm_remove: None,
            update: Default::default(),
        };
        this.make_input(Field::Search, "", "Search hosts", false, false, cx);
        this.make_quick_inputs(cx);
        this.check_for_update(cx);
        this
    }

    // ---------- inputs ----------

    fn make_input(
        &mut self,
        f: Field,
        text: &str,
        placeholder: &str,
        mono: bool,
        masked: bool,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let mut i = TextInput::new(cx, text.to_string(), placeholder);
            if mono {
                i = i.mono();
            }
            if masked {
                i = i.masked();
            }
            i
        });
        let sub = cx.subscribe(&input, move |this, _, ev: &InputEvent, cx| {
            this.on_field(f, ev, cx)
        });
        self.fields.insert(f, input);
        self.field_subs.insert(f, sub);
    }

    fn make_quick_inputs(&mut self, cx: &mut Context<Self>) {
        self.make_input(Field::QuickLogin, "", "user@192.168.1.20", true, false, cx);
        self.make_input(Field::QuickPort, "22", "22", true, false, cx);
        self.field_err.remove(&Field::QuickLogin);
    }

    pub fn text_of(&self, f: Field, cx: &App) -> String {
        self.fields
            .get(&f)
            .map(|i| i.read(cx).text())
            .unwrap_or_default()
    }

    /// Build the inspector inputs for the current selection.
    fn rebuild_fields(&mut self, cx: &mut Context<Self>) {
        for f in [
            Field::HostName,
            Field::HostAddr,
            Field::HostUser,
            Field::HostPort,
            Field::NetLabel,
            Field::NetCidr,
            Field::KeyName,
            Field::KeyPass,
            Field::KeyComment,
        ] {
            self.fields.remove(&f);
            self.field_subs.remove(&f);
            self.field_err.remove(&f);
        }
        match self.sel.clone() {
            Sel::Host(a) => {
                let Some(h) = self.model.topo.hosts.get(&a).cloned() else {
                    return;
                };
                self.make_input(Field::HostName, &a, "name", false, false, cx);
                self.make_input(
                    Field::HostAddr,
                    &h.hostname,
                    "192.168.1.20 or server.example.com",
                    true,
                    false,
                    cx,
                );
                self.make_input(
                    Field::HostUser,
                    h.user.as_deref().unwrap_or(""),
                    "same as on this device",
                    true,
                    false,
                    cx,
                );
                let port = h.port.map(|p| p.to_string()).unwrap_or_default();
                self.make_input(Field::HostPort, &port, "22", true, false, cx);
            }
            Sel::Net(id) => {
                let Some(n) = self.model.topo.nets.get(&id).cloned() else {
                    return;
                };
                self.make_input(
                    Field::NetLabel,
                    n.label.as_deref().unwrap_or(""),
                    &id,
                    false,
                    false,
                    cx,
                );
                self.make_input(
                    Field::NetCidr,
                    n.cidr.as_deref().unwrap_or(""),
                    "192.168.1.0/24",
                    true,
                    false,
                    cx,
                );
            }
            Sel::NewKey => {
                let base = format!("id_ed25519_{}", self.model.device.replace('.', "_"));
                let names = self.model.key_names();
                let name = (1..)
                    .map(|n| {
                        if n == 1 {
                            base.clone()
                        } else {
                            format!("{base}_{n}")
                        }
                    })
                    .find(|n| !names.contains(n))
                    .unwrap();
                self.make_input(Field::KeyName, &name, "id_ed25519", true, false, cx);
                self.make_input(Field::KeyPass, "", "recommended", false, true, cx);
                self.make_input(
                    Field::KeyComment,
                    &paths::default_comment(),
                    "comment",
                    true,
                    false,
                    cx,
                );
            }
            Sel::Key(_) | Sel::None => {}
        }
    }

    /// After undo/redo: show the model's values in the open inputs.
    fn sync_fields(&mut self, cx: &mut Context<Self>) {
        self.field_err
            .retain(|f, _| matches!(f, Field::QuickLogin | Field::QuickPort | Field::KeyName));
        let vals: Vec<(Field, String)> = match &self.sel {
            Sel::Host(a) => match self.model.topo.hosts.get(a) {
                Some(h) => vec![
                    (Field::HostName, a.clone()),
                    (Field::HostAddr, h.hostname.clone()),
                    (Field::HostUser, h.user.clone().unwrap_or_default()),
                    (
                        Field::HostPort,
                        h.port.map(|p| p.to_string()).unwrap_or_default(),
                    ),
                ],
                None => vec![],
            },
            Sel::Net(id) => match self.model.topo.nets.get(id) {
                Some(n) => vec![
                    (Field::NetLabel, n.label.clone().unwrap_or_default()),
                    (Field::NetCidr, n.cidr.clone().unwrap_or_default()),
                ],
                None => vec![],
            },
            _ => vec![],
        };
        for (f, v) in vals {
            if let Some(i) = self.fields.get(&f) {
                i.update(cx, |i, cx| i.set_text(&v, cx));
            }
        }
    }

    fn on_field(&mut self, f: Field, ev: &InputEvent, cx: &mut Context<Self>) {
        let text = match ev {
            InputEvent::Submit => {
                match f {
                    Field::QuickLogin | Field::QuickPort => self.quick_add(cx),
                    Field::KeyName | Field::KeyPass | Field::KeyComment => self.generate_key(cx),
                    _ => {}
                }
                return;
            }
            InputEvent::Changed(s) => s.trim().to_string(),
        };
        self.field_err.remove(&f);
        let alias = match &self.sel {
            Sel::Host(a) => Some(a.clone()),
            _ => None,
        };
        let net = match &self.sel {
            Sel::Net(id) => Some(id.clone()),
            _ => None,
        };
        let err = |m: &mut HashMap<Field, String>, msg: &str| {
            m.insert(f, msg.to_string());
        };
        match f {
            Field::Search => self.query = text.to_lowercase(),
            Field::HostName => {
                let Some(old) = alias else { return };
                if text == old {
                } else if !valid_alias(&text) {
                    err(&mut self.field_err, "Use letters, digits, - _ . only.");
                } else if self.model.topo.hosts.contains_key(&text) {
                    err(&mut self.field_err, "Another host already has this name.");
                } else {
                    self.model
                        .edit("host-name", |t| model::rename_host(t, &old, &text));
                    self.sel = Sel::Host(text);
                }
            }
            Field::HostAddr => {
                let Some(a) = alias else { return };
                if text.is_empty() || text.contains(char::is_whitespace) {
                    err(
                        &mut self.field_err,
                        "Enter an address, e.g. 192.168.1.20 or server.example.com.",
                    );
                } else {
                    self.model.edit(&format!("addr:{a}"), |t| {
                        if let Some(h) = t.hosts.get_mut(&a) {
                            h.hostname = text;
                        }
                    });
                }
            }
            Field::HostUser => {
                let Some(a) = alias else { return };
                if text.contains(char::is_whitespace) {
                    err(&mut self.field_err, "A user name has no spaces.");
                } else {
                    self.model.edit(&format!("user:{a}"), |t| {
                        if let Some(h) = t.hosts.get_mut(&a) {
                            h.user = (!text.is_empty()).then_some(text);
                        }
                    });
                }
            }
            Field::HostPort => {
                let Some(a) = alias else { return };
                let port = if text.is_empty() {
                    Some(None)
                } else {
                    text.parse::<u16>()
                        .ok()
                        .filter(|p| *p != 0)
                        .map(|p| (p != 22).then_some(p))
                };
                match port {
                    Some(p) => self.model.edit(&format!("port:{a}"), |t| {
                        if let Some(h) = t.hosts.get_mut(&a) {
                            h.port = p;
                        }
                    }),
                    None => err(&mut self.field_err, "Port is a number from 1 to 65535."),
                }
            }
            Field::NetLabel => {
                let Some(id) = net else { return };
                self.model.edit(&format!("label:{id}"), |t| {
                    if let Some(n) = t.nets.get_mut(&id) {
                        n.label = (!text.is_empty()).then_some(text);
                    }
                });
            }
            Field::NetCidr => {
                let Some(id) = net else { return };
                if !text.is_empty() && parse_cidr(&text).is_none() {
                    err(&mut self.field_err, "Use a range like 192.168.1.0/24.");
                } else {
                    self.model.edit(&format!("cidr:{id}"), |t| {
                        if let Some(n) = t.nets.get_mut(&id) {
                            n.cidr = (!text.is_empty()).then_some(text);
                        }
                    });
                }
            }
            Field::QuickLogin
            | Field::QuickPort
            | Field::KeyName
            | Field::KeyPass
            | Field::KeyComment => {}
        }
        cx.notify();
    }

    // ---------- selection and pages ----------

    pub fn select(&mut self, sel: Sel, cx: &mut Context<Self>) {
        if self.sel != sel {
            self.sel = sel;
            self.confirm_remove = None;
            self.rebuild_fields(cx);
        }
        self.menu = None;
        cx.notify();
    }

    pub fn select_host(&mut self, alias: &str, tab: HostTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.select(Sel::Host(alias.to_string()), cx);
    }

    pub fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        self.menu = None;
        cx.notify();
    }

    /// Drop a selection whose subject no longer exists.
    fn fix_selection(&mut self, cx: &mut Context<Self>) {
        let gone = match &self.sel {
            Sel::Host(a) => !self.model.topo.hosts.contains_key(a),
            Sel::Net(id) => !self.model.topo.nets.contains_key(id),
            Sel::Key(k) => !self.model.key_names().contains(k),
            _ => false,
        };
        if gone {
            self.select(Sel::None, cx);
        }
    }

    pub fn toast(&mut self, msg: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.toast_seq += 1;
        let seq = self.toast_seq;
        self.toast = Some((msg.into(), error, seq));
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(3200))
                .await;
            this.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|t| t.2 == seq) {
                    this.toast = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    // ---------- actions ----------

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if self.model.undo() {
            self.after_history(cx);
        } else {
            self.toast("Nothing to undo.", false, cx);
        }
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if self.model.redo() {
            self.after_history(cx);
        } else {
            self.toast("Nothing to redo.", false, cx);
        }
    }

    fn after_history(&mut self, cx: &mut Context<Self>) {
        self.fix_selection(cx);
        self.sync_fields(cx);
        cx.notify();
    }

    fn delete_selection(&mut self, _: &DeleteSelection, _: &mut Window, cx: &mut Context<Self>) {
        match self.sel.clone() {
            Sel::Host(a) => self.delete_host(&a, cx),
            Sel::Net(id) => self.delete_net(&id, cx),
            _ => {}
        }
    }

    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
        } else if self.quick_open {
            self.quick_open = false;
        } else {
            self.select(Sel::None, cx);
        }
        window.focus(&self.focus);
        cx.notify();
    }

    pub fn delete_host(&mut self, alias: &str, cx: &mut Context<Self>) {
        self.model.edit("", |t| model::delete_host(t, alias));
        self.fix_selection(cx);
        self.toast(
            format!("Deleted {alias}. Ctrl+Z brings it back."),
            false,
            cx,
        );
    }

    pub fn delete_net(&mut self, id: &str, cx: &mut Context<Self>) {
        self.model.edit("", |t| model::delete_net(t, id));
        self.fix_selection(cx);
        self.toast(
            format!("Deleted network {id}. Its hosts are now under No network."),
            false,
            cx,
        );
    }

    pub fn duplicate_host(&mut self, alias: &str, cx: &mut Context<Self>) {
        let mut new = None;
        self.model
            .edit("", |t| new = model::duplicate_host(t, alias));
        if let Some(n) = new {
            self.select_host(&n, HostTab::Network, cx);
        }
    }

    pub fn add_network(&mut self, cx: &mut Context<Self>) {
        let id = model::unique_net_id(&self.model.topo);
        let lay = self.layout();
        let right = lay
            .nets
            .iter()
            .map(|(_, r)| r[0] + r[2])
            .fold(0f32, f32::max);
        self.model.edit("", |t| {
            t.nets.insert(
                id.clone(),
                sshsync_core::topology::Net {
                    kind: NetKind::Lan,
                    label: Some("New network".into()),
                    cidr: None,
                    rect: Some([
                        if right > 0. { right + 40. } else { 0. },
                        0.,
                        2. * SLOT_W + NET_PAD,
                        NET_TOP + SLOT_H + NET_PAD,
                    ]),
                },
            );
        });
        self.set_page(Page::Node, cx);
        self.select(Sel::Net(id), cx);
    }

    pub fn open_quick(&mut self, cx: &mut Context<Self>) {
        self.make_quick_inputs(cx);
        self.quick_open = true;
        if self.page == Page::Creds {
            self.page = Page::Node;
        }
        cx.notify();
    }

    /// Add a host from `user@address` and a port.
    pub fn quick_add(&mut self, cx: &mut Context<Self>) {
        let login = self.text_of(Field::QuickLogin, cx).trim().to_string();
        let port_text = self.text_of(Field::QuickPort, cx).trim().to_string();
        let (user, rest) = match login.rsplit_once('@') {
            Some((u, a)) => (Some(u.to_string()).filter(|u| !u.is_empty()), a.to_string()),
            None => (None, login.clone()),
        };
        let (addr, login_port) = match rest.rsplit_once(':') {
            Some((a, p)) if !a.contains(':') && p.parse::<u16>().is_ok() => {
                (a.to_string(), p.parse::<u16>().ok())
            }
            _ => (rest.clone(), None),
        };
        if addr.is_empty()
            || addr.contains(char::is_whitespace)
            || user
                .as_deref()
                .is_some_and(|u| u.contains(char::is_whitespace))
        {
            self.field_err.insert(
                Field::QuickLogin,
                "Type a login like user@192.168.1.20 or user@server.example.com.".into(),
            );
            cx.notify();
            return;
        }
        let port = match login_port {
            Some(p) => p,
            None if port_text.is_empty() => 22,
            None => match port_text.parse::<u16>().ok().filter(|p| *p != 0) {
                Some(p) => p,
                None => {
                    self.field_err
                        .insert(Field::QuickPort, "Port is a number from 1 to 65535.".into());
                    cx.notify();
                    return;
                }
            },
        };
        let t = &self.model.topo;
        let ip: Option<IpAddr> = addr.parse().ok();
        let base = match ip {
            Some(_) => addr.replace(['.', ':'], "-"),
            None => addr.split('.').next().unwrap_or("host").to_string(),
        };
        let alias = model::unique_alias(t, &base);
        // An IP inside a LAN's range belongs to that network.
        let net = ip.and_then(|ip| {
            t.nets
                .iter()
                .filter(|(_, n)| n.cidr.as_deref().is_some_and(|c| cidr_contains(c, ip)))
                .max_by_key(|(_, n)| n.cidr.as_deref().and_then(parse_cidr).map(|(_, p)| p))
                .map(|(id, _)| id.clone())
        });
        let host = Host {
            hostname: addr,
            user,
            port: (port != 22).then_some(port),
            net: net.clone(),
            ..Default::default()
        };
        self.model.edit("", |t| {
            t.hosts.insert(alias.clone(), host);
        });
        self.quick_open = false;
        self.make_quick_inputs(cx);
        self.select_host(&alias, HostTab::Network, cx);
        let where_ = net
            .map(|n| format!(" in {}", self.net_label(&n)))
            .unwrap_or_default();
        self.toast(
            format!("Added {alias}{where_}. Apply config to use `ssh {alias}`."),
            false,
            cx,
        );
    }

    pub fn generate_key(&mut self, cx: &mut Context<Self>) {
        let name = self.text_of(Field::KeyName, cx).trim().to_string();
        let pass = self.text_of(Field::KeyPass, cx);
        let comment = self.text_of(Field::KeyComment, cx).trim().to_string();
        let req = NewKey {
            name: &name,
            comment: &comment,
            passphrase: (!pass.is_empty()).then_some(pass.as_str()),
        };
        match key::generate(&self.model.ssh_dir, &req) {
            Ok(_) => {
                self.model.reload_keys();
                let dev = self.model.device.clone();
                self.model.edit("", |t| {
                    model::policy(t, &name, &dev);
                });
                self.creds_open = true;
                self.select(Sel::Key(name.clone()), cx);
                self.toast(
                    format!("Created {name}. Its private key stays on this device."),
                    false,
                    cx,
                );
            }
            Err(e) => {
                self.field_err.insert(Field::KeyName, e.to_string());
                cx.notify();
            }
        }
    }

    pub fn remove_key(&mut self, name: &str, cx: &mut Context<Self>) {
        let on_disk = self.model.key_info(name).is_some();
        if on_disk {
            if let Err(e) = key::remove(&self.model.ssh_dir, name) {
                self.toast(e.to_string(), true, cx);
                return;
            }
            self.model.reload_keys();
        }
        self.model.edit("", |t| {
            t.keys.remove(name);
            for h in t.hosts.values_mut() {
                if h.key.as_deref() == Some(name) {
                    h.key = None;
                }
            }
        });
        self.confirm_remove = None;
        self.select(Sel::None, cx);
        let msg = if on_disk {
            format!(
                "Removed {name}. The files are in ~/.ssh/{} if you need them back.",
                key::TRASH_DIR
            )
        } else {
            format!("Forgot {name}.")
        };
        self.toast(msg, false, cx);
    }

    pub fn apply_config(&mut self, cx: &mut Context<Self>) {
        let at = self.model.at().map(str::to_string);
        match self.model.topo.apply(&self.model.ssh_dir, at.as_deref()) {
            Ok(a) => {
                let n = self.model.topo.hosts.len() - a.skipped.len();
                let mut msg = format!(
                    "Config applied: {n} host{} ready for ssh.",
                    if n == 1 { "" } else { "s" }
                );
                if !a.skipped.is_empty() {
                    msg += &format!(" Not reachable from here: {}.", a.skipped.join(", "));
                }
                self.toast(msg, false, cx);
            }
            Err(e) => self.toast(e.to_string(), true, cx),
        }
    }

    pub fn set_here(&mut self, net: Option<String>, cx: &mut Context<Self>) {
        self.model.manual_at = net;
        self.model.refresh_location();
        cx.notify();
    }

    pub fn toggle_key_host(&mut self, key: &str, alias: &str, cx: &mut Context<Self>) {
        let dev = self.model.device.clone();
        self.model.edit("", |t| {
            let p = model::policy(t, key, &dev);
            if !p.hosts.remove(alias) {
                p.hosts.insert(alias.to_string());
            }
        });
        cx.notify();
    }

    pub fn toggle_key_device(&mut self, key: &str, device: &str, cx: &mut Context<Self>) {
        let me = self.model.device.clone();
        let held = self
            .model
            .topo
            .keys
            .get(key)
            .map(|p| p.devices.contains(device))
            .unwrap_or(device == me);
        let count = self
            .model
            .topo
            .keys
            .get(key)
            .map(|p| p.devices.len())
            .unwrap_or(1);
        if held && count <= 1 {
            self.toast("A key must be held by at least one device.", true, cx);
            return;
        }
        self.model.edit("", |t| {
            Model::ensure_device(t, device);
            let p = model::policy(t, key, &me);
            if !p.devices.remove(device) {
                p.devices.insert(device.to_string());
            }
        });
        cx.notify();
    }

    pub fn set_host_key(&mut self, alias: &str, key: Option<String>, cx: &mut Context<Self>) {
        self.model.edit("", |t| {
            if let Some(h) = t.hosts.get_mut(alias) {
                h.key = key;
            }
        });
        cx.notify();
    }

    // ---------- canvas geometry ----------

    pub fn layout(&self) -> Layout {
        layout(&self.model.topo)
    }

    pub fn net_label(&self, id: &str) -> String {
        if id == OUTSIDE {
            return "outside your networks".into();
        }
        self.model
            .topo
            .nets
            .get(id)
            .and_then(|n| n.label.clone())
            .unwrap_or_else(|| id.to_string())
    }

    pub fn start_host_drag(
        &mut self,
        alias: &str,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        window.focus(&self.focus);
        let orig = self.layout().hosts.get(alias).copied().unwrap_or([0., 0.]);
        self.drag = Some(Drag::Host {
            alias: alias.to_string(),
            start: ev.position,
            orig,
            moved: false,
        });
        if self.sel != Sel::Host(alias.to_string()) {
            self.select_host(alias, HostTab::Network, cx);
        }
        self.menu = None;
        cx.notify();
    }

    pub fn start_net_drag(
        &mut self,
        id: &str,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        window.focus(&self.focus);
        let lay = self.layout();
        let Some(orig) = lay.nets.iter().find(|(n, _)| n == id).map(|(_, r)| *r) else {
            return;
        };
        let members = self
            .model
            .topo
            .hosts
            .iter()
            .filter(|(_, h)| h.net.as_deref() == Some(id) && h.pos.is_some())
            .map(|(a, h)| (a.clone(), h.pos.unwrap()))
            .collect();
        self.drag = Some(Drag::Net {
            id: id.to_string(),
            start: ev.position,
            orig,
            members,
        });
        self.select(Sel::Net(id.to_string()), cx);
    }

    pub fn start_pan(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        self.menu = None;
        self.drag = Some(Drag::Pan {
            start: ev.position,
            orig: self.pan,
            moved: false,
        });
        cx.notify();
    }

    pub fn on_drag_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.drag.is_some() && ev.pressed_button != Some(MouseButton::Left) {
            self.end_drag(cx);
            return;
        }
        let z = self.zoom;
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let d = |start: Point<Pixels>| {
            (
                f32::from(ev.position.x - start.x),
                f32::from(ev.position.y - start.y),
            )
        };
        match drag {
            Drag::Host {
                alias,
                start,
                orig,
                moved,
            } => {
                let (dx, dy) = d(*start);
                if !*moved && dx.abs() + dy.abs() < 4. {
                    return;
                }
                *moved = true;
                let pos = [orig[0] + dx / z, orig[1] + dy / z];
                let alias = alias.clone();
                if let Some(h) = self.model.preview().hosts.get_mut(&alias) {
                    h.pos = Some(pos);
                }
            }
            Drag::Net {
                id,
                start,
                orig,
                members,
            } => {
                let (dx, dy) = d(*start);
                let (dx, dy) = (dx / z, dy / z);
                let rect = [orig[0] + dx, orig[1] + dy, orig[2], orig[3]];
                let id = id.clone();
                let members = members.clone();
                let t = self.model.preview();
                if let Some(n) = t.nets.get_mut(&id) {
                    n.rect = Some(rect);
                }
                for (a, p) in members {
                    if let Some(h) = t.hosts.get_mut(&a) {
                        h.pos = Some([p[0] + dx, p[1] + dy]);
                    }
                }
            }
            Drag::Pan { start, orig, moved } => {
                let (dx, dy) = d(*start);
                if dx.abs() + dy.abs() > 3. {
                    *moved = true;
                }
                self.pan = (orig.0 + dx, orig.1 + dy);
            }
        }
        cx.notify();
    }

    pub fn end_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        match drag {
            Drag::Host {
                alias, moved: true, ..
            } => {
                // Dropping a host inside a network box moves it into that network.
                let lay = self.layout();
                let Some(p) = lay.hosts.get(&alias) else {
                    return;
                };
                let (cx_, cy_) = (p[0] + NODE_W / 2., p[1] + NODE_H / 2.);
                let target = lay
                    .nets
                    .iter()
                    .filter(|(_, r)| {
                        cx_ >= r[0] && cx_ <= r[0] + r[2] && cy_ >= r[1] && cy_ <= r[1] + r[3]
                    })
                    .min_by(|a, b| (a.1[2] * a.1[3]).total_cmp(&(b.1[2] * b.1[3])))
                    .map(|(id, _)| id.clone());
                let before = self
                    .model
                    .topo
                    .hosts
                    .get(&alias)
                    .and_then(|h| h.net.clone());
                if before != target {
                    if let Some(h) = self.model.preview().hosts.get_mut(&alias) {
                        h.net = target.clone();
                    }
                    let to = target
                        .map(|n| self.net_label(&n))
                        .unwrap_or_else(|| "No network".into());
                    self.model.commit();
                    self.toast(format!("Moved {alias} to {to}."), false, cx);
                } else {
                    self.model.commit();
                }
            }
            Drag::Host { .. } => {}
            Drag::Net { .. } => self.model.commit(),
            Drag::Pan { moved: false, .. } => {
                self.quick_open = false;
                self.select(Sel::None, cx);
            }
            Drag::Pan { .. } => {}
        }
        cx.notify();
    }

    pub fn on_wheel(&mut self, ev: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let d = ev.delta.pixel_delta(px(24.));
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        if ev.modifiers.control || ev.modifiers.platform {
            let m = (
                f32::from(ev.position.x) - SIDEBAR_W,
                f32::from(ev.position.y),
            );
            self.zoom_at((dy * 0.002).exp(), m, cx);
        } else {
            self.pan = (self.pan.0 + dx, self.pan.1 + dy);
            cx.notify();
        }
    }

    /// Zoom by `factor`, keeping workspace point `m` still.
    pub fn zoom_at(&mut self, factor: f32, m: (f32, f32), cx: &mut Context<Self>) {
        let z = (self.zoom * factor).clamp(0.3, 2.5);
        let k = z / self.zoom;
        self.pan = (m.0 - (m.0 - self.pan.0) * k, m.1 - (m.1 - self.pan.1) * k);
        self.zoom = z;
        cx.notify();
    }

    pub fn open_menu(&mut self, alias: &str, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if self.sel != Sel::Host(alias.to_string()) {
            self.select_host(alias, self.tab, cx);
        }
        self.menu = Some(Menu {
            pos: ev.position,
            alias: alias.to_string(),
        });
        cx.notify();
    }
}

/// Place networks and hosts. Stored rects and positions win; the rest is laid out in a grid.
pub fn layout(t: &Topology) -> Layout {
    let mut nets = Vec::new();
    let mut hosts = BTreeMap::new();
    let max_right = t
        .nets
        .values()
        .filter_map(|n| n.rect)
        .map(|r| r[0] + r[2])
        .fold(f32::MIN, f32::max);
    let mut x = if max_right > f32::MIN {
        max_right + 40.
    } else {
        0.
    };
    for (id, n) in &t.nets {
        let auto: Vec<&String> = t
            .hosts
            .iter()
            .filter(|(_, h)| h.net.as_deref() == Some(id.as_str()) && h.pos.is_none())
            .map(|(a, _)| a)
            .collect();
        let rect = n.rect.unwrap_or_else(|| {
            let cnt = auto.len().max(1);
            let cols = cnt.min(3);
            let rows = cnt.div_ceil(cols);
            let r = [
                x,
                0.,
                NET_PAD * 2. + (cols - 1) as f32 * SLOT_W + NODE_W,
                NET_TOP + (rows - 1) as f32 * SLOT_H + NODE_H + NET_PAD,
            ];
            x += r[2] + 40.;
            r
        });
        let cols = (((rect[2] - NET_PAD * 2. - NODE_W) / SLOT_W).floor() as usize + 1).max(1);
        for (i, a) in auto.iter().enumerate() {
            hosts.insert(
                a.to_string(),
                [
                    rect[0] + NET_PAD + (i % cols) as f32 * SLOT_W,
                    rect[1] + NET_TOP + (i / cols) as f32 * SLOT_H,
                ],
            );
        }
        nets.push((id.clone(), rect));
    }
    let bottom = nets.iter().map(|(_, r)| r[1] + r[3]).fold(0f32, f32::max);
    let y0 = if nets.is_empty() { 0. } else { bottom + 50. };
    let loose = t.hosts.iter().filter(|(_, h)| {
        h.pos.is_none() && !h.net.as_ref().is_some_and(|n| t.nets.contains_key(n))
    });
    for (i, (a, _)) in loose.enumerate() {
        hosts.insert(
            a.clone(),
            [(i % 4) as f32 * SLOT_W, y0 + (i / 4) as f32 * SLOT_H],
        );
    }
    for (a, h) in &t.hosts {
        if let Some(p) = h.pos {
            hosts.insert(a.clone(), p);
        }
    }
    Layout { nets, hosts }
}

impl Render for SshSync {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = match self.page {
            Page::Node => self.render_canvas(window, cx).into_any_element(),
            Page::List => self.render_list(cx).into_any_element(),
            Page::Creds => self.render_creds(cx).into_any_element(),
        };
        div()
            .id("root")
            .key_context("SshSync")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::delete_selection))
            .on_action(cx.listener(Self::dismiss))
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .bg(bg())
            .font_family(UI)
            .text_size(px(13.))
            .text_color(text())
            .child(self.render_sidebar(cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .overflow_hidden()
                    .bg(canvas())
                    .child(workspace)
                    .child(self.render_floating(cx)),
            )
            .child(self.render_inspector(cx))
            .when_some(
                self.menu.as_ref().map(|m| (m.pos, m.alias.clone())),
                |d, (pos, alias)| {
                    d.child(deferred(
                        anchored()
                            .position(pos)
                            .snap_to_window()
                            .child(self.render_menu(&alias, cx)),
                    ))
                },
            )
            .when_some(self.toast.clone(), |d, (msg, error, _)| {
                d.child(
                    div()
                        .absolute()
                        .bottom(px(76.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .max_w(px(560.))
                                .px(px(14.))
                                .py(px(9.))
                                .rounded(px(10.))
                                .bg(card())
                                .border_1()
                                .border_color(if error { red() } else { line() })
                                .shadow_lg()
                                .text_size(px(12.5))
                                .text_color(if error { red() } else { text() })
                                .child(msg),
                        ),
                )
            })
    }
}

/// Shown instead of the app when the saved data cannot be read.
pub struct ErrorView(pub String);

impl Render for ErrorView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .bg(bg())
            .font_family(UI)
            .text_color(text())
            .child(
                div()
                    .text_size(px(16.))
                    .child("sshsync can't open your data"),
            )
            .child(
                div()
                    .max_w(px(560.))
                    .text_size(px(12.5))
                    .text_color(muted())
                    .child(self.0.clone()),
            )
            .child(div().text_size(px(12.)).text_color(faint()).child(
                "Nothing was changed. Fix or move the file above, then start sshsync again.",
            ))
    }
}
