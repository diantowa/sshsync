//! The inspector: always an editor. Every change saves right away;
//! Ctrl+Z / Ctrl+Shift+Z undo and redo.

use gpui::{ClickEvent, Context, div, prelude::*, px};
use sshsync_core::topology::{NetKind, OUTSIDE};

use crate::app::*;
use crate::theme::*;
use crate::ui::*;

impl SshSync {
    fn field(&self, label: &str, f: Field) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(muted())
                    .child(label.to_string()),
            )
            .children(self.fields.get(&f).cloned())
            .when_some(self.field_err.get(&f).cloned(), |d, e| {
                d.child(div().text_size(px(11.5)).text_color(red()).child(e))
            })
    }

    pub fn render_inspector(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.sel.clone() {
            Sel::Host(a) => self.inspect_host(&a, cx).into_any_element(),
            Sel::Net(id) => self.inspect_net(&id, cx).into_any_element(),
            Sel::Key(k) => self.inspect_key(&k, cx).into_any_element(),
            Sel::NewKey => self.inspect_new_key(cx).into_any_element(),
            Sel::None => self.inspect_none().into_any_element(),
        };
        div()
            .flex_none()
            .w(px(INSPECTOR_W))
            .h_full()
            .flex()
            .flex_col()
            .bg(panel())
            .border_l_1()
            .border_color(line())
            .when_some(self.model.problem.clone(), |d, p| {
                d.child(
                    div()
                        .m(px(12.))
                        .mb_0()
                        .p(px(10.))
                        .rounded(px(9.))
                        .bg(red().opacity(0.12))
                        .border_1()
                        .border_color(red().opacity(0.5))
                        .text_size(px(12.))
                        .text_color(red())
                        .child(format!("Not saved yet: {p}")),
                )
            })
            .child(
                div()
                    .id("inspector")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(div().flex().flex_col().gap(px(12.)).p(px(14.)).child(body)),
            )
    }

    fn header(&self, kind: &str) -> gpui::Div {
        div().pt(px(4.)).child(caption(kind.to_string()))
    }

    fn inspect_none(&self) -> impl IntoElement {
        let t = &self.model.topo;
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.header("Inspector"))
            .child(note(
                "Select a host, a network or a key to edit it. Right-click a host for more.",
            ))
            .child(
                seg("Overview")
                    .child(kv("Hosts", t.hosts.len().to_string(), false))
                    .child(kv("Networks", t.nets.len().to_string(), false))
                    .child(kv("Keys", self.model.key_names().len().to_string(), false))
                    .child(kv(
                        "SSH folder",
                        self.model.ssh_dir.display().to_string(),
                        true,
                    )),
            )
            .child(
                seg("Shortcuts")
                    .child(kv("Ctrl+Z", "Undo", false))
                    .child(kv("Ctrl+Shift+Z", "Redo", false))
                    .child(kv("Delete", "Delete selected", false))
                    .child(kv("Ctrl+Wheel", "Zoom the canvas", false)),
            )
    }

    fn inspect_host(&mut self, alias: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(h) = self.model.topo.hosts.get(alias).cloned() else {
            return div().into_any_element();
        };
        let tab = self.tab;
        let tab_btn = |id: &str, label: &str, on: bool| {
            div()
                .id(eid(id))
                .flex_1()
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .text_size(px(12.5))
                .cursor_pointer()
                .when(on, |d| d.bg(hover()).text_color(text()))
                .when(!on, |d| {
                    d.text_color(muted()).hover(|s| s.text_color(text()))
                })
                .child(label.to_string())
        };
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.header("Host"))
            .child(self.field("Name", Field::HostName))
            .child(
                div()
                    .flex()
                    .p(px(3.))
                    .gap(px(3.))
                    .rounded(px(9.))
                    .bg(field())
                    .border_1()
                    .border_color(line())
                    .child(
                        tab_btn("tab-net", "Network", tab == HostTab::Network).on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.tab = HostTab::Network;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        tab_btn("tab-cred", "Credentials", tab == HostTab::Credentials).on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.tab = HostTab::Credentials;
                                cx.notify();
                            }),
                        ),
                    ),
            );

        if tab == HostTab::Network {
            // Connection
            col = col.child(
                seg("Connection")
                    .child(self.field("Address", Field::HostAddr))
                    .child(
                        div()
                            .flex()
                            .gap(px(10.))
                            .child(div().flex_1().child(self.field("User", Field::HostUser)))
                            .child(div().w(px(90.)).child(self.field("Port", Field::HostPort))),
                    ),
            );
            // Reachability
            let mut chips = div().flex().flex_wrap().gap(px(6.));
            let cur = h.net.clone();
            {
                let a = alias.to_string();
                chips = chips.child(chip("hnet-none", "No network", cur.is_none()).on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let a = a.clone();
                        this.model.edit("", |t| {
                            if let Some(h) = t.hosts.get_mut(&a) {
                                h.net = None;
                            }
                        });
                        cx.notify();
                    }),
                ));
            }
            for id in self.model.topo.nets.keys().cloned().collect::<Vec<_>>() {
                let a = alias.to_string();
                let on = cur.as_deref() == Some(id.as_str());
                let label = self.net_label(&id);
                chips = chips.child(chip(format!("hnet-{id}"), label, on).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        let (a, id) = (a.clone(), id.clone());
                        this.model.edit("", |t| {
                            if let Some(h) = t.hosts.get_mut(&a) {
                                h.net = Some(id);
                                h.pos = None;
                            }
                        });
                        cx.notify();
                    },
                )));
            }
            let a = alias.to_string();
            col = col.child(
                seg("Reachability")
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted())
                            .child("Network it lives in"),
                    )
                    .child(chips)
                    .child(
                        toggle(
                            "exposed",
                            "Reachable from anywhere (public address)",
                            h.exposed,
                        )
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                let a = a.clone();
                                this.model.edit("", |t| {
                                    if let Some(h) = t.hosts.get_mut(&a) {
                                        h.exposed = !h.exposed;
                                    }
                                });
                                cx.notify();
                            },
                        )),
                    )
                    .child(note(
                        "sshsync picks the route by itself, through another host if needed.",
                    )),
            );
            // Current route
            let at = self.model.at().map(str::to_string);
            let here = at
                .as_deref()
                .map(|n| self.net_label(n))
                .unwrap_or_else(|| "unknown location".into());
            let mut route = seg("Current route");
            match self.model.topo.route(alias, at.as_deref()) {
                Ok(chain) => {
                    let sentence = if chain.len() == 1 {
                        format!("You connect to {alias} directly.")
                    } else {
                        format!(
                            "You reach {alias} through {}.",
                            chain[..chain.len() - 1].join(", then ")
                        )
                    };
                    route = route.child(div().text_size(px(12.5)).child(sentence));
                    let mut steps = vec![("You".to_string(), here.clone(), muted())];
                    for j in &chain[..chain.len() - 1] {
                        steps.push(("Jump through".into(), j.clone(), text()));
                    }
                    steps.push(("Destination".into(), alias.to_string(), green()));
                    let mut list = div().flex().flex_col();
                    let last = steps.len() - 1;
                    for (i, (k, v, c)) in steps.into_iter().enumerate() {
                        list = list.child(
                            div()
                                .flex()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .w(px(10.))
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .child(dot(c, 8.).mt(px(5.)))
                                        .when(i < last, |d| {
                                            d.child(div().w(px(1.)).h(px(22.)).bg(line()))
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div().text_size(px(11.)).text_color(faint()).child(k),
                                        )
                                        .child(div().text_size(px(12.5)).child(v)),
                                ),
                        );
                    }
                    route = route.child(list);
                }
                Err(why) => {
                    route = route
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(red())
                                .child(format!("Can't reach {alias} from {here}: {why}.")),
                        )
                        .child(note("sshsync retries by itself once a route is available."));
                }
            }
            if at.is_none() {
                route = route.child(note("Your location is unknown, so every host is assumed reachable. Give a LAN network its IP range to detect it."));
            }
            col = col.child(route);
        } else {
            // Credentials
            let names = self.model.key_names();
            let mut chips = div().flex().flex_wrap().gap(px(6.));
            {
                let a = alias.to_string();
                chips = chips.child(chip("hkey-none", "None", h.key.is_none()).on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.set_host_key(&a, None, cx)),
                ));
            }
            for k in &names {
                let a = alias.to_string();
                let k2 = k.clone();
                chips = chips.child(
                    chip(
                        format!("hkey-{k}"),
                        k.clone(),
                        h.key.as_deref() == Some(k.as_str()),
                    )
                    .font_family(MONO)
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            this.set_host_key(&a, Some(k2.clone()), cx)
                        },
                    )),
                );
            }
            col = col.child(
                seg("Key used to log in")
                    .child(chips)
                    .when(names.is_empty(), |d| d.child(note("No keys yet.")))
                    .child(btn("hkey-new", "+ New key").on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.select(Sel::NewKey, cx)),
                    )),
            );
            if let Some(k) = h.key.clone() {
                let allowed = self
                    .model
                    .topo
                    .keys
                    .get(&k)
                    .is_some_and(|p| p.hosts.contains(alias));
                let (a, k2, k3) = (alias.to_string(), k.clone(), k.clone());
                let info = self.model.key_info(&k).cloned();
                col = col.child(
                    seg("On this host")
                        .child(toggle("hkey-allowed", "Public key is in this host's authorized_keys", allowed).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_key_host(&k2, &a, cx))))
                        .when(!allowed, |d| {
                            d.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(accent())
                                    .child(format!("! Add {k}.pub to the host's ~/.ssh/authorized_keys, then switch this on.")),
                            )
                        })
                        .when_some(info, |d, i| d.child(kv("Fingerprint", i.fingerprint, true)))
                        .child(btn("hkey-open", "Open key").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select(Sel::Key(k3.clone()), cx)))),
                );
            }
        }
        let a = alias.to_string();
        col.child(div().flex().gap(px(8.)).pt(px(4.)).child(
            danger("host-delete", "Delete host").on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.delete_host(&a.clone(), cx)),
            ),
        ))
        .into_any_element()
    }

    fn inspect_net(&mut self, id: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(n) = self.model.topo.nets.get(id).cloned() else {
            return div().into_any_element();
        };
        let mut kinds = div().flex().gap(px(6.));
        for (k, label) in [
            (NetKind::Lan, "LAN"),
            (NetKind::Tailscale, "Tailscale"),
            (NetKind::Public, "Public"),
        ] {
            let id2 = id.to_string();
            kinds = kinds.child(chip(format!("kind-{label}"), label, n.kind == k).on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let id2 = id2.clone();
                    this.model.edit("", |t| {
                        if let Some(n) = t.nets.get_mut(&id2) {
                            n.kind = k;
                        }
                    });
                    cx.notify();
                }),
            ));
        }
        let at = self.model.at().map(str::to_string);
        let here = at.as_deref() == Some(id);
        let manual = self.model.manual_at.is_some();
        let members = self
            .model
            .topo
            .hosts
            .values()
            .filter(|h| h.net.as_deref() == Some(id))
            .count();
        let (id_here, id_del) = (id.to_string(), id.to_string());
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.header("Network"))
            .child(self.field("Name", Field::NetLabel))
            .child(
                seg("Network")
                    .child(div().text_size(px(11.5)).text_color(muted()).child("Kind"))
                    .child(kinds)
                    .child(self.field("IP range", Field::NetCidr))
                    .child(note("Used to detect when you're on this network.")),
            )
            .child(
                seg("Location")
                    .child(if here {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .text_size(px(12.5))
                            .text_color(green())
                            .child(dot(green(), 7.))
                            .child("You're here")
                    } else {
                        div().text_size(px(12.5)).text_color(muted()).child(format!(
                            "You're {}.",
                            match at.as_deref() {
                                Some(OUTSIDE) => "outside your networks".to_string(),
                                Some(o) => format!("at {}", self.net_label(o)),
                                None => "at an unknown location".to_string(),
                            }
                        ))
                    })
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .when(!here, |d| {
                                d.child(btn("net-here", "I'm here").on_click(cx.listener(
                                    move |this, _: &ClickEvent, _, cx| {
                                        this.set_here(Some(id_here.clone()), cx)
                                    },
                                )))
                            })
                            .when(manual, |d| {
                                d.child(btn("net-auto", "Detect automatically").on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.set_here(None, cx)
                                    }),
                                ))
                            }),
                    ),
            )
            .child(note(format!(
                "{members} host{} in this network.",
                if members == 1 { "" } else { "s" }
            )))
            .child(danger("net-delete", "Delete network").on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.delete_net(&id_del.clone(), cx)
                }),
            ))
            .into_any_element()
    }

    fn inspect_key(&mut self, name: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let info = self.model.key_info(name).cloned();
        let policy = self.model.topo.keys.get(name).cloned();
        let me = self.model.device.clone();
        let mut devices: Vec<String> = self.model.topo.devices.keys().cloned().collect();
        if !devices.contains(&me) {
            devices.insert(0, me.clone());
        }

        let mut info_seg = seg("Key info");
        match &info {
            Some(i) => {
                info_seg = info_seg
                    .child(kv("Type", i.algorithm.clone(), false))
                    .child(kv("Fingerprint", i.fingerprint.clone(), true))
                    .child(kv(
                        "Comment",
                        if i.comment.is_empty() {
                            "—".into()
                        } else {
                            i.comment.clone()
                        },
                        false,
                    ))
                    .child(kv(
                        "Passphrase",
                        match i.encrypted {
                            Some(true) => "Set",
                            Some(false) => "None: anyone with the file can use it",
                            None => "Unknown",
                        },
                        false,
                    ))
                    .child(kv(
                        "Files",
                        match (i.has_private, i.has_public) {
                            (true, true) => "private + public",
                            (true, false) => "private only",
                            (false, true) => "public only",
                            (false, false) => "none",
                        },
                        false,
                    ))
                    .when_some(i.warning.clone(), |d, w| {
                        d.child(div().text_size(px(12.)).text_color(accent()).child(w))
                    });
            }
            None => {
                info_seg = info_seg.child(note(format!(
                    "The key file is not in {}.",
                    self.model.ssh_dir.display()
                )))
            }
        }

        let mut dev_seg =
            seg("Devices holding it").child(note("Only your own devices hold the private key."));
        for d in &devices {
            let held = policy
                .as_ref()
                .map(|p| p.devices.contains(d))
                .unwrap_or(d == &me);
            let label = if d == &me {
                format!("{d} (this device)")
            } else {
                d.clone()
            };
            let (n, d2) = (name.to_string(), d.clone());
            dev_seg = dev_seg.child(toggle(format!("kdev-{d}"), label, held).on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_key_device(&n, &d2, cx)),
            ));
        }

        let mut host_seg = seg("Hosts allowing it")
            .child(note("Hosts whose authorized_keys has this public key."));
        let hosts: Vec<(String, Option<String>)> = self
            .model
            .topo
            .hosts
            .iter()
            .map(|(a, h)| (a.clone(), h.key.clone()))
            .collect();
        if hosts.is_empty() {
            host_seg = host_seg.child(note("No hosts yet."));
        }
        for (a, used) in hosts {
            let allowed = policy.as_ref().is_some_and(|p| p.hosts.contains(&a));
            let missing = !allowed && used.as_deref() == Some(name);
            let label = if missing {
                format!("! {a} (uses it, not installed)")
            } else {
                a.clone()
            };
            let (n, a2) = (name.to_string(), a.clone());
            host_seg = host_seg.child(
                toggle(format!("khost-{a}"), label, allowed)
                    .when(missing, |d| d.text_color(accent()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.toggle_key_host(&n, &a2, cx)
                    })),
            );
        }

        let confirming = self.confirm_remove.as_deref() == Some(name);
        let n = name.to_string();
        let remove_label = match (info.is_some(), confirming) {
            (true, false) => "Remove key",
            (true, true) => "Click again to move it to the trash",
            (false, false) => "Forget this key",
            (false, true) => "Click again to forget it",
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.header("Key"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(dot(key_color(name), 9.))
                    .child(div().text_size(px(15.)).mono_strong().child(name.to_string())),
            )
            .child(info_seg)
            .child(dev_seg)
            .child(host_seg)
            .child(
                seg("Security")
                    .child(note("Removing moves the files to a trash folder inside ~/.ssh; nothing is deleted for good."))
                    .child(danger("key-remove", remove_label).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if this.confirm_remove.as_deref() == Some(n.as_str()) {
                            this.remove_key(&n.clone(), cx);
                        } else {
                            this.confirm_remove = Some(n.clone());
                            cx.notify();
                        }
                    }))),
            )
            .into_any_element()
    }

    fn inspect_new_key(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.header("New key"))
            .child(
                seg("Create an ed25519 key")
                    .child(self.field("File name", Field::KeyName))
                    .child(self.field("Passphrase", Field::KeyPass))
                    .child(self.field("Comment", Field::KeyComment))
                    .child(note("The private key stays on this device. A passphrase protects it if the file is ever copied."))
                    .child(primary("key-generate", "Create key").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.generate_key(cx)))),
            )
    }
}
