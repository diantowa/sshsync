//! Rendering of the sidebar, the three workspace pages, the floating controls
//! and the context menu.

use gpui::{
    AnyElement, ClickEvent, Context, MouseButton, MouseDownEvent, MouseUpEvent, PathBuilder,
    Window, canvas, div, point, prelude::*, px,
};
use sshsync_core::location::Source;
use sshsync_core::topology::{NetKind, Reach};

use crate::app::*;
use crate::theme::*;
use crate::ui::*;

/// Hosts shown when the search box is filtered.
fn matches(q: &str, alias: &str, hostname: &str) -> bool {
    q.is_empty() || alias.to_lowercase().contains(q) || hostname.to_lowercase().contains(q)
}

impl SshSync {
    pub fn reach_color(&self, alias: &str) -> gpui::Hsla {
        match self.model.topo.reach(alias, self.model.at()) {
            Reach::Unreachable(_) => red(),
            _ => green(),
        }
    }

    /// One plain line about how a host is reached from here.
    pub fn route_text(&self, alias: &str) -> String {
        match self.model.topo.route(alias, self.model.at()) {
            Ok(chain) if chain.len() == 1 => "Direct".into(),
            Ok(chain) => format!("via {}", chain[..chain.len() - 1].join(" → ")),
            Err(_) => "Not reachable from here".into(),
        }
    }

    /// Issues that need the user, for the Credentials page and the sidebar dot.
    pub fn cred_issues(&self) -> Vec<(String, String, Sel)> {
        let mut out = Vec::new();
        for k in &self.model.keys {
            if k.has_private && k.encrypted == Some(false) {
                out.push((
                    k.name.clone(),
                    "has no passphrase: anyone who copies the file can use it".into(),
                    Sel::Key(k.name.clone()),
                ));
            }
            if let Some(w) = &k.warning {
                out.push((k.name.clone(), w.clone(), Sel::Key(k.name.clone())));
            }
        }
        for name in self.model.topo.keys.keys() {
            if self.model.key_info(name).is_none() {
                out.push((
                    name.clone(),
                    "is listed but its file is not on this device".into(),
                    Sel::Key(name.clone()),
                ));
            }
        }
        for i in self.model.topo.audit() {
            let sel = if self.model.topo.hosts.contains_key(&i.subject) {
                Sel::Host(i.subject.clone())
            } else {
                Sel::Key(i.subject.clone())
            };
            out.push((i.subject, i.msg, sel));
        }
        out
    }

    // ---------- sidebar ----------

    pub fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let update = self.render_update(cx);
        let t = &self.model.topo;
        let q = self.query.clone();
        let mut groups: Vec<(String, String, Vec<String>)> = t
            .nets
            .iter()
            .map(|(id, n)| {
                let hosts = t
                    .hosts
                    .iter()
                    .filter(|(a, h)| {
                        h.net.as_deref() == Some(id.as_str()) && matches(&q, a, &h.hostname)
                    })
                    .map(|(a, _)| a.clone())
                    .collect();
                (
                    id.clone(),
                    n.label.clone().unwrap_or_else(|| id.clone()),
                    hosts,
                )
            })
            .collect();
        let loose: Vec<String> = t
            .hosts
            .iter()
            .filter(|(a, h)| {
                !h.net.as_ref().is_some_and(|n| t.nets.contains_key(n))
                    && matches(&q, a, &h.hostname)
            })
            .map(|(a, _)| a.clone())
            .collect();
        if !loose.is_empty() || t.nets.is_empty() {
            groups.push((String::new(), "No network".into(), loose));
        }
        let total = t.hosts.len();
        let keys = self.model.key_names();
        let warn = !self.cred_issues().is_empty();

        let mut tree = div().flex().flex_col().gap(px(1.));
        for (id, label, hosts) in groups {
            let folded = self.folded.contains(&id);
            let net_sel = !id.is_empty() && self.sel == Sel::Net(id.clone());
            let fid = id.clone();
            let sid = id.clone();
            tree = tree.child(
                div()
                    .id(eid(format!("folder-{id}")))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(net_sel, |d| d.bg(hover()))
                    .hover(|s| s.bg(hover()))
                    .child(
                        div()
                            .id(eid(format!("fold-{id}")))
                            .w(px(14.))
                            .text_color(faint())
                            .text_size(px(10.))
                            .child(if folded { "▶" } else { "▼" })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                if !this.folded.remove(&fid) {
                                    this.folded.insert(fid.clone());
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .heading()
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(faint())
                            .child(hosts.len().to_string()),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if sid.is_empty() {
                            if !this.folded.remove(&sid) {
                                this.folded.insert(sid.clone());
                            }
                            cx.notify();
                        } else {
                            this.select(Sel::Net(sid.clone()), cx);
                        }
                    })),
            );
            if folded {
                continue;
            }
            for a in hosts {
                let h = &self.model.topo.hosts[&a];
                let selected = self.sel == Sel::Host(a.clone());
                let color = self.reach_color(&a);
                let a2 = a.clone();
                let a3 = a.clone();
                tree = tree.child(
                    div()
                        .id(eid(format!("side-host-{a}")))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(28.))
                        .pl(px(28.))
                        .pr(px(8.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(selected, |d| d.bg(accent().opacity(0.14)))
                        .when(!selected, |d| d.hover(|s| s.bg(hover())))
                        .child(dot(color, 7.))
                        .child(div().flex_none().child(a.clone()))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(11.))
                                .text_color(faint())
                                .font_family(MONO)
                                .child(h.hostname.clone()),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.select_host(&a2, HostTab::Network, cx)
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                this.open_menu(&a3, ev, cx)
                            }),
                        ),
                );
            }
        }

        let mut cred_list = div().flex().flex_col().gap(px(1.));
        if self.creds_open {
            for k in &keys {
                let p = self.model.topo.keys.get(k);
                let (d, h) = p
                    .map(|p| (p.devices.len(), p.hosts.len()))
                    .unwrap_or((0, 0));
                let selected = self.sel == Sel::Key(k.clone());
                let k2 = k.clone();
                cred_list = cred_list.child(
                    div()
                        .id(eid(format!("side-key-{k}")))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(28.))
                        .pl(px(28.))
                        .pr(px(8.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(selected, |d| d.bg(accent().opacity(0.14)))
                        .when(!selected, |d| d.hover(|s| s.bg(hover())))
                        .child(dot(key_color(k), 7.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .font_family(MONO)
                                .text_size(px(12.))
                                .child(k.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(11.))
                                .text_color(faint())
                                .child(format!("{d} dev · {h} hosts")),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.select(Sel::Key(k2.clone()), cx)
                        })),
                );
            }
            cred_list = cred_list.child(
                div()
                    .id("side-new-key")
                    .flex()
                    .items_center()
                    .h(px(28.))
                    .pl(px(28.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_color(accent())
                    .text_size(px(12.))
                    .hover(|s| s.bg(hover()))
                    .child("+ New key")
                    .on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.select(Sel::NewKey, cx)),
                    ),
            );
        }

        div()
            .flex_none()
            .w(px(SIDEBAR_W))
            .h_full()
            .flex()
            .flex_col()
            .bg(panel())
            .border_r_1()
            .border_color(line())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .px(px(16.))
                    .h(px(52.))
                    .child(
                        div()
                            .size(px(22.))
                            .rounded(px(6.))
                            .bg(accent())
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.))
                            .wordmark()
                            .text_color(gpui::white())
                            .child("s"),
                    )
                    .child(
                        div()
                            .text_size(px(15.))
                            .wordmark()
                            .child("sshsync"),
                    ),
            )
            .child(
                div()
                    .px(px(12.))
                    .pb(px(10.))
                    .children(self.fields.get(&Field::Search).cloned()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .px(px(16.))
                    .h(px(30.))
                    .gap(px(8.))
                    .child(caption("Hosts"))
                    .child(div().flex_1())
                    .child(pill(total.to_string()))
                    .child(
                        div()
                            .id("side-add-host")
                            .size(px(22.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(muted())
                            .cursor_pointer()
                            .hover(|s| s.bg(hover()).text_color(text()))
                            .child("+")
                            .on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.open_quick(cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .id("side-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .px(px(8.))
                    .child(tree),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(8.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(line())
                    .child(
                        div()
                            .id("side-creds")
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .h(px(32.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .when(self.page == Page::Creds, |d| d.bg(hover()))
                            .hover(|s| s.bg(hover()))
                            .child(
                                div()
                                    .w(px(14.))
                                    .text_size(px(10.))
                                    .text_color(faint())
                                    .child(if self.creds_open { "▼" } else { "▶" }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .heading()
                                    .child("Credentials"),
                            )
                            .when(warn, |d| d.child(dot(accent(), 7.)))
                            .child(pill(keys.len().to_string()))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.creds_open = !this.creds_open || this.page != Page::Creds;
                                this.set_page(Page::Creds, cx);
                            })),
                    )
                    .child(cred_list)
                    .children(update)
                    .child(
                        div()
                            .px(px(8.))
                            .pt(px(8.))
                            .text_size(px(11.))
                            .text_color(faint())
                            .child(format!("This device: {}", self.model.device)),
                    ),
            )
    }

    // ---------- floating controls ----------

    pub fn render_floating(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.page;
        let loc = &self.model.location;
        let (here, here_color) = match (&loc.source, loc.at()) {
            (Source::Manual, Some(n)) => (
                format!("You're at {} (set by you)", self.net_label(n)),
                accent(),
            ),
            (Source::Detected(_), Some(n)) => (format!("You're at {}", self.net_label(n)), green()),
            (Source::NoMatch, _) => ("Outside your networks".to_string(), muted()),
            _ => (
                "Location unknown: give a network its IP range".to_string(),
                faint(),
            ),
        };
        let view_btn = |id: &str, label: &str, on: bool| {
            div()
                .id(eid(id))
                .h(px(26.))
                .px(px(12.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(on, |d| d.bg(hover()).text_color(text()))
                .when(!on, |d| {
                    d.text_color(muted()).hover(|s| s.text_color(text()))
                })
                .child(label.to_string())
        };
        let bar = || {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .p(px(4.))
                .rounded(px(10.))
                .bg(panel())
                .border_1()
                .border_color(line())
                .shadow_lg()
        };
        let empty = self.model.topo.hosts.is_empty();
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .top(px(14.))
                    .left(px(14.))
                    .flex()
                    .gap(px(8.))
                    .child(
                        bar()
                            .child(view_btn("view-node", "Node", page == Page::Node).on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.set_page(Page::Node, cx)
                                }),
                            ))
                            .child(view_btn("view-list", "List", page == Page::List).on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.set_page(Page::List, cx)
                                }),
                            )),
                    )
                    .child(
                        bar()
                            .px(px(12.))
                            .gap(px(8.))
                            .child(dot(here_color, 7.))
                            .child(div().text_size(px(12.)).text_color(muted()).child(here)),
                    ),
            )
            .when(page != Page::Creds && !(empty && page == Page::Node), |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom(px(18.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            bar()
                                .child(btn("tool-host", "+ Host").border_0().on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| this.open_quick(cx)),
                                ))
                                .child(btn("tool-net", "+ Network").border_0().on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| this.add_network(cx)),
                                ))
                                .child(div().w(px(1.)).h(px(20.)).mx(px(4.)).bg(line()))
                                .child(primary("tool-apply", "Apply config").on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.apply_config(cx)
                                    }),
                                )),
                        ),
                )
            })
            .when(page == Page::Node, |d| {
                d.child(
                    div().absolute().bottom(px(18.)).right(px(14.)).child(
                        bar()
                            .child(btn("zoom-out", "−").border_0().w(px(30.)).px_0().on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.zoom_at(1. / 1.2, (400., 300.), cx)
                                }),
                            ))
                            .child(
                                div()
                                    .id("zoom-reset")
                                    .w(px(48.))
                                    .flex()
                                    .justify_center()
                                    .text_size(px(12.))
                                    .text_color(muted())
                                    .cursor_pointer()
                                    .child(format!("{}%", (self.zoom * 100.).round()))
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.zoom = 1.;
                                        this.pan = (40., 70.);
                                        cx.notify();
                                    })),
                            )
                            .child(btn("zoom-in", "+").border_0().w(px(30.)).px_0().on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.zoom_at(1.2, (400., 300.), cx)
                                }),
                            )),
                    ),
                )
            })
    }

    // ---------- quick add ----------

    fn render_quick(&mut self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let login = self.fields.get(&Field::QuickLogin).cloned();
        let port = self.fields.get(&Field::QuickPort).cloned();
        let err = self
            .field_err
            .get(&Field::QuickLogin)
            .or(self.field_err.get(&Field::QuickPort))
            .cloned();
        div()
            .id("quick")
            .occlude()
            .w(px(420.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(22.))
            .rounded(px(16.))
            .bg(panel())
            .border_1()
            .border_color(line())
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(if compact { 15. } else { 18. }))
                            .heading_strong()
                            .child(if compact { "Add a host" } else { "Add your first host" }),
                    )
                    .when(compact, |d| {
                        d.child(
                            div()
                                .id("quick-close")
                                .size(px(24.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.))
                                .text_color(muted())
                                .cursor_pointer()
                                .hover(|s| s.bg(hover()))
                                .child("✕")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.quick_open = false;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(!compact, |d| d.child(note("Type the login you use with ssh. sshsync places the host for you; you can change the details later.")))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(div().flex_1().flex().flex_col().gap(px(5.)).child(caption("Login")).children(login))
                    .child(div().w(px(80.)).flex().flex_col().gap(px(5.)).child(caption("Port")).children(port)),
            )
            .when_some(err, |d, e| d.child(div().text_size(px(12.)).text_color(red()).child(e)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().text_size(px(11.5)).text_color(faint()).child("No account, no cloud: everything stays on this device."))
                    .child(primary("quick-add", "Add host").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.quick_add(cx)))),
            )
    }

    // ---------- Node canvas ----------

    pub fn render_canvas(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lay = self.layout();
        let z = self.zoom;
        let (px0, py0) = self.pan;
        let sx = move |x: f32| px0 + x * z;
        let sy = move |y: f32| py0 + y * z;
        let at = self.model.at().map(str::to_string);
        let lens = match &self.sel {
            Sel::Key(k) => Some(k.clone()),
            _ => None,
        };

        let mut layer = div().absolute().inset_0();

        // Network boxes.
        for (id, r) in &lay.nets {
            let n = &self.model.topo.nets[id];
            let selected = self.sel == Sel::Net(id.clone());
            let here = at.as_deref() == Some(id.as_str());
            let kind = match n.kind {
                NetKind::Lan => "LAN",
                NetKind::Tailscale => "Tailscale",
                NetKind::Public => "Public",
            };
            let id2 = id.clone();
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(sx(r[0])))
                    .top(px(sy(r[1])))
                    .w(px(r[2] * z))
                    .h(px(r[3] * z))
                    .rounded(px(16. * z))
                    .bg(panel().opacity(0.55))
                    .border_1()
                    .border_color(if selected { accent() } else { line() })
                    .child(
                        div()
                            .id(eid(format!("net-{id}")))
                            .flex()
                            .items_center()
                            .gap(px(8. * z))
                            .h(px(40. * z))
                            .px(px(14. * z))
                            .cursor_grab()
                            .text_size(px(12. * z))
                            .child(
                                div()
                                    .heading_strong()
                                    .whitespace_nowrap()
                                    .child(
                                        n.label
                                            .clone()
                                            .unwrap_or_else(|| id.clone())
                                            .to_uppercase(),
                                    ),
                            )
                            .child(div().text_color(faint()).text_size(px(11. * z)).child(kind))
                            .when_some(n.cidr.clone(), |d, c| {
                                d.child(
                                    div()
                                        .font_family(MONO)
                                        .text_color(faint())
                                        .text_size(px(11. * z))
                                        .child(c),
                                )
                            })
                            .when(here, |d| {
                                d.child(div().flex_1()).child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5. * z))
                                        .text_size(px(11. * z))
                                        .text_color(green())
                                        .child(dot(green(), 6. * z))
                                        .child("You're here"),
                                )
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    this.start_net_drag(&id2, ev, window, cx)
                                }),
                            ),
                    ),
            );
        }

        // Jump lines (read-only: sshsync picks routes by itself).
        let mut edges = Vec::new();
        for (a, h) in &self.model.topo.hosts {
            if let (Some(j), Some(pa)) = (&h.jump, lay.hosts.get(a))
                && let Some(pj) = lay.hosts.get(j)
            {
                let bad = matches!(
                    self.model.topo.reach(a, at.as_deref()),
                    Reach::Unreachable(_)
                );
                edges.push((
                    (sx(pj[0] + NODE_W), sy(pj[1] + NODE_H / 2.)),
                    (sx(pa[0]), sy(pa[1] + NODE_H / 2.)),
                    bad,
                ));
            }
        }
        layer = layer.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let o = bounds.origin;
                    for ((ax, ay), (bx, by), bad) in &edges {
                        let mut pb = PathBuilder::stroke(px(1.5 * z.max(0.6)));
                        if *bad {
                            pb = pb.dash_array(&[px(5.), px(4.)]);
                        }
                        let mx = (ax + bx) / 2.;
                        pb.move_to(point(o.x + px(*ax), o.y + px(*ay)));
                        pb.cubic_bezier_to(
                            point(o.x + px(*bx), o.y + px(*by)),
                            point(o.x + px(mx), o.y + px(*ay)),
                            point(o.x + px(mx), o.y + px(*by)),
                        );
                        if let Ok(path) = pb.build() {
                            window.paint_path(
                                path,
                                if *bad {
                                    red().opacity(0.7)
                                } else {
                                    muted().opacity(0.7)
                                },
                            );
                        }
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        );

        // Host nodes.
        for (a, p) in &lay.hosts {
            let h = &self.model.topo.hosts[a];
            let selected = self.sel == Sel::Host(a.clone());
            let color = self.reach_color(a);
            let login = match (&h.user, h.port) {
                (Some(u), Some(p)) => format!("{u}@{}:{p}", h.hostname),
                (Some(u), None) => format!("{u}@{}", h.hostname),
                (None, Some(p)) => format!("{}:{p}", h.hostname),
                (None, None) => h.hostname.clone(),
            };
            // Key lens: who may use the selected key.
            let (allowed, missing, dim) = match &lens {
                Some(k) => {
                    let allowed = self
                        .model
                        .topo
                        .keys
                        .get(k)
                        .is_some_and(|p| p.hosts.contains(a));
                    let missing = !allowed && h.key.as_deref() == Some(k.as_str());
                    (allowed, missing, !allowed && !missing)
                }
                None => (false, false, false),
            };
            let border = if selected {
                accent()
            } else if allowed {
                green()
            } else if missing {
                accent()
            } else {
                line()
            };
            let shared = h.key.as_ref().map(|k| {
                self.model
                    .topo
                    .hosts
                    .values()
                    .filter(|o| o.key.as_ref() == Some(k))
                    .count()
            });
            let a_drag = a.clone();
            let a_menu = a.clone();
            let a_badge = a.clone();
            layer = layer.child(
                div()
                    .id(eid(format!("node-{a}")))
                    .absolute()
                    .left(px(sx(p[0])))
                    .top(px(sy(p[1])))
                    .w(px(NODE_W * z))
                    .h(px(NODE_H * z))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .px(px(12. * z))
                    .py(px(10. * z))
                    .rounded(px(12. * z))
                    .bg(card())
                    .when(selected, |d| d.border_2())
                    .when(!selected, |d| d.border_1())
                    .when(lens.is_some() && allowed && !selected, |d| {
                        d.border_dashed()
                    })
                    .border_color(border)
                    .when(dim, |d| d.opacity(0.45))
                    .shadow_md()
                    .cursor_pointer()
                    .text_size(px(13. * z))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.start_host_drag(&a_drag, ev, window, cx)
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            this.open_menu(&a_menu, ev, cx)
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7. * z))
                            .child(dot(color, 7. * z))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .heading_strong()
                                    .child(a.clone()),
                            )
                            .when(missing, |d| {
                                d.child(
                                    div()
                                        .text_color(accent())
                                        .heading_strong()
                                        .child("!"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(px(11. * z))
                            .text_color(faint())
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(login),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6. * z))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(11. * z))
                                    .text_color(muted())
                                    .whitespace_nowrap()
                                    .child(self.route_text(a)),
                            )
                            .when_some(h.key.clone(), |d, k| {
                                d.child(
                                    div()
                                        .id(eid(format!("badge-{a}")))
                                        .flex()
                                        .items_center()
                                        .gap(px(4. * z))
                                        .px(px(6. * z))
                                        .h(px(18. * z))
                                        .rounded(px(9. * z))
                                        .bg(key_color(&k).opacity(0.18))
                                        .text_color(key_color(&k))
                                        .text_size(px(10.5 * z))
                                        .font_family(MONO)
                                        .child(k.clone())
                                        .when(shared.unwrap_or(0) > 1, |d| {
                                            d.child(format!("×{}", shared.unwrap_or(0)))
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                                                cx.stop_propagation();
                                                this.select_host(
                                                    &a_badge,
                                                    HostTab::Credentials,
                                                    cx,
                                                );
                                            }),
                                        ),
                                )
                            }),
                    ),
            );
        }

        let empty = self.model.topo.hosts.is_empty();
        let quick = self.quick_open || empty;
        div()
            .id("canvas")
            .absolute()
            .inset_0()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| this.start_pan(ev, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(Self::on_drag_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_drag(cx)),
            )
            .on_scroll_wheel(cx.listener(Self::on_wheel))
            .child(layer)
            .when(quick, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(self.render_quick(!empty, cx)),
                )
            })
    }

    // ---------- List ----------

    pub fn render_list(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.model.topo;
        let q = self.query.clone();
        let mut groups: Vec<(Option<String>, Vec<String>)> = t
            .nets
            .keys()
            .map(|id| {
                let hosts = t
                    .hosts
                    .iter()
                    .filter(|(a, h)| {
                        h.net.as_deref() == Some(id.as_str()) && matches(&q, a, &h.hostname)
                    })
                    .map(|(a, _)| a.clone())
                    .collect();
                (Some(id.clone()), hosts)
            })
            .collect();
        let loose: Vec<String> = t
            .hosts
            .iter()
            .filter(|(a, h)| {
                !h.net.as_ref().is_some_and(|n| t.nets.contains_key(n))
                    && matches(&q, a, &h.hostname)
            })
            .map(|(a, _)| a.clone())
            .collect();
        if !loose.is_empty() {
            groups.push((None, loose));
        }
        let at = self.model.at().map(str::to_string);

        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(26.))
            .pt(px(64.))
            .pb(px(90.))
            .px(px(28.));
        if t.hosts.is_empty() {
            col = col.child(
                div()
                    .flex()
                    .justify_center()
                    .pt(px(60.))
                    .child(self.render_quick(false, cx)),
            );
        }
        for (net, hosts) in groups {
            let (title, sub) = match &net {
                Some(id) => {
                    let n = &self.model.topo.nets[id];
                    let kind = match n.kind {
                        NetKind::Lan => "LAN",
                        NetKind::Tailscale => "Tailscale",
                        NetKind::Public => "Public",
                    };
                    let here = if at.as_deref() == Some(id.as_str()) {
                        " · You're here"
                    } else {
                        ""
                    };
                    (
                        self.net_label(id),
                        format!(
                            "{kind}{}{here}",
                            n.cidr
                                .as_ref()
                                .map(|c| format!(" · {c}"))
                                .unwrap_or_default()
                        ),
                    )
                }
                None => ("No network".into(), String::new()),
            };
            let net_id = net.clone();
            let mut grid = div().flex().flex_wrap().gap(px(12.));
            for a in &hosts {
                let h = &self.model.topo.hosts[a];
                let selected = self.sel == Sel::Host(a.clone());
                let a1 = a.clone();
                let a2 = a.clone();
                let login = format!(
                    "{}{}{}",
                    h.user.as_ref().map(|u| format!("{u}@")).unwrap_or_default(),
                    h.hostname,
                    h.port.map(|p| format!(":{p}")).unwrap_or_default()
                );
                grid = grid.child(
                    div()
                        .id(eid(format!("card-{a}")))
                        .w(px(270.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .p(px(14.))
                        .rounded(px(12.))
                        .bg(card())
                        .border_1()
                        .border_color(if selected { accent() } else { line() })
                        .cursor_pointer()
                        .hover(|s| s.bg(hover()))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(dot(self.reach_color(a), 7.))
                                .child(
                                    div()
                                        .flex_1()
                                        .heading_strong()
                                        .child(a.clone()),
                                )
                                .when_some(h.key.clone(), |d, k| {
                                    d.child(
                                        div()
                                            .px(px(7.))
                                            .h(px(18.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(9.))
                                            .bg(key_color(&k).opacity(0.18))
                                            .text_color(key_color(&k))
                                            .font_family(MONO)
                                            .text_size(px(10.5))
                                            .child(k),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .font_family(MONO)
                                .text_size(px(11.5))
                                .text_color(faint())
                                .child(login),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(muted())
                                .child(self.route_text(a)),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.select_host(&a1, HostTab::Network, cx)
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                this.open_menu(&a2, ev, cx)
                            }),
                        ),
                );
            }
            if hosts.is_empty() {
                grid = grid.child(note("No hosts here yet. Drag one in on the Node view, or pick this network in a host's inspector."));
            }
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .id(eid(format!(
                                "list-net-{}",
                                net_id.clone().unwrap_or_default()
                            )))
                            .flex()
                            .items_baseline()
                            .gap(px(10.))
                            .cursor_pointer()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .heading_strong()
                                    .child(title),
                            )
                            .child(div().text_size(px(11.5)).text_color(faint()).child(sub))
                            .child(pill(hosts.len().to_string()))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if let Some(id) = &net_id {
                                    this.select(Sel::Net(id.clone()), cx);
                                }
                            })),
                    )
                    .child(grid),
            );
        }
        div()
            .id("list")
            .absolute()
            .inset_0()
            .overflow_y_scroll()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.menu = None;
                    cx.notify();
                }),
            )
            .child(col)
    }

    // ---------- Credentials ----------

    pub fn render_creds(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let issues = self.cred_issues();
        let names = self.model.key_names();
        let mut devices: Vec<String> = self.model.topo.devices.keys().cloned().collect();
        if !devices.contains(&self.model.device) {
            devices.insert(0, self.model.device.clone());
        }

        let mut attention = div().flex().flex_col().gap(px(2.));
        for (i, (subject, msg, sel)) in issues.iter().enumerate() {
            let sel = sel.clone();
            attention = attention.child(
                div()
                    .id(eid(format!("issue-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_h(px(32.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(hover()))
                    .child(dot(accent(), 7.))
                    .child(
                        div().flex_1().text_size(px(12.5)).child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .mono_strong()
                                        .child(subject.clone()),
                                )
                                .child(div().text_color(muted()).child(msg.clone())),
                        ),
                    )
                    .child(div().text_size(px(12.)).text_color(accent()).child("Open"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Sel::Host(a) = &sel {
                            this.select_host(&a.clone(), HostTab::Credentials, cx);
                        } else {
                            this.select(sel.clone(), cx);
                        }
                    })),
            );
        }

        let mut grid = div().flex().flex_wrap().gap(px(14.));
        for name in &names {
            let info = self.model.key_info(name).cloned();
            let policy = self.model.topo.keys.get(name).cloned().unwrap_or_default();
            let selected = self.sel == Sel::Key(name.clone());
            let (pass_text, pass_color) = match info.as_ref().and_then(|i| i.encrypted) {
                Some(true) => ("Passphrase set", green()),
                Some(false) => ("No passphrase", accent()),
                None if info.is_none() => ("File not on this device", accent()),
                None => ("Passphrase unknown", faint()),
            };
            let users: Vec<String> = self
                .model
                .topo
                .hosts
                .iter()
                .filter(|(_, h)| h.key.as_deref() == Some(name.as_str()))
                .map(|(a, _)| a.clone())
                .collect();
            let mut dev_chips = div().flex().flex_wrap().gap(px(6.));
            for d in &devices {
                let held = policy.devices.contains(d)
                    || (!self.model.topo.keys.contains_key(name) && d == &self.model.device);
                dev_chips = dev_chips.child(
                    div()
                        .px(px(8.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .rounded(px(11.))
                        .border_1()
                        .text_size(px(11.5))
                        .when(held, |d| d.border_color(green()).text_color(green()))
                        .when(!held, |d| {
                            d.border_dashed().border_color(line()).text_color(faint())
                        })
                        .child(d.clone()),
                );
            }
            let mut host_chips = div().flex().flex_wrap().gap(px(6.));
            let mut any_host = false;
            for a in policy.hosts.iter() {
                any_host = true;
                host_chips = host_chips.child(
                    div()
                        .px(px(8.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .rounded(px(11.))
                        .bg(hover())
                        .text_size(px(11.5))
                        .text_color(text())
                        .child(a.clone()),
                );
            }
            for a in users.iter().filter(|a| !policy.hosts.contains(*a)) {
                any_host = true;
                host_chips = host_chips.child(
                    div()
                        .px(px(8.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .rounded(px(11.))
                        .border_1()
                        .border_color(accent())
                        .text_size(px(11.5))
                        .text_color(accent())
                        .child(format!("! {a}")),
                );
            }
            if !any_host {
                host_chips = host_chips.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(faint())
                        .child("Not allowed on any host yet"),
                );
            }
            let n2 = name.clone();
            grid = grid.child(
                div()
                    .id(eid(format!("keycard-{name}")))
                    .w(px(300.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .p(px(16.))
                    .rounded(px(14.))
                    .bg(card())
                    .border_1()
                    .border_color(if selected { accent() } else { line() })
                    .cursor_pointer()
                    .hover(|s| s.bg(hover()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(dot(key_color(name), 9.))
                            .child(
                                div()
                                    .flex_1()
                                    .mono_strong()
                                    .child(name.clone()),
                            ),
                    )
                    .when_some(info.clone(), |d, i| {
                        d.child(
                            div()
                                .font_family(MONO)
                                .text_size(px(11.))
                                .text_color(faint())
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(format!("{} · {}", i.algorithm, i.fingerprint)),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .text_color(pass_color)
                            .child(dot(pass_color, 6.))
                            .child(pass_text),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(caption("Devices holding it"))
                            .child(dev_chips),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(caption("Hosts allowing it"))
                            .child(host_chips),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.select(Sel::Key(n2.clone()), cx)
                    })),
            );
        }
        if names.is_empty() {
            grid = grid.child(note("No SSH keys on this device yet. Create one: it takes a second and stays on this device."));
        }

        div()
            .id("creds")
            .absolute()
            .inset_0()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(22.))
                    .pt(px(64.))
                    .pb(px(40.))
                    .px(px(28.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(div().text_size(px(20.)).heading_strong().child("Credentials"))
                                    .child(note("Your SSH keys, which devices hold them and which hosts accept them.")),
                            )
                            .child(primary("creds-new", "+ New key").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.select(Sel::NewKey, cx)))),
                    )
                    .when(!issues.is_empty(), |d| d.child(seg(format!("Needs attention · {}", issues.len())).child(attention)))
                    .when_some(self.model.key_error.clone(), |d, e| d.child(div().text_color(red()).text_size(px(12.)).child(e)))
                    .child(grid),
            )
    }

    // ---------- context menu ----------

    pub fn render_menu(&mut self, alias: &str, cx: &mut Context<Self>) -> AnyElement {
        let item = |id: &str, title: &str, sub: &str, danger: bool| {
            div()
                .id(eid(id))
                .flex()
                .flex_col()
                .px(px(10.))
                .py(px(7.))
                .rounded(px(7.))
                .cursor_pointer()
                .hover(|s| s.bg(hover()))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(if danger { red() } else { text() })
                        .child(title.to_string()),
                )
                .when(!sub.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(faint())
                            .child(sub.to_string()),
                    )
                })
        };
        let (a1, a2, a3, a4) = (
            alias.to_string(),
            alias.to_string(),
            alias.to_string(),
            alias.to_string(),
        );
        div()
            .id("menu")
            .occlude()
            .w(px(210.))
            .flex()
            .flex_col()
            .p(px(4.))
            .rounded(px(10.))
            .bg(panel())
            .border_1()
            .border_color(line())
            .shadow_lg()
            .font_family(UI)
            .on_mouse_down_out(cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                if ev.button == MouseButton::Left {
                    this.menu = None;
                    cx.notify();
                }
            }))
            .child(
                item("menu-net", "Network", "address, user, port", false).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| this.select_host(&a1, HostTab::Network, cx),
                )),
            )
            .child(
                item("menu-cred", "Credentials", "which key logs in", false).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        this.select_host(&a2, HostTab::Credentials, cx)
                    },
                )),
            )
            .child(div().h(px(1.)).my(px(4.)).bg(line()))
            .child(
                item("menu-dup", "Duplicate", "", false).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        this.menu = None;
                        this.duplicate_host(&a3, cx);
                    },
                )),
            )
            .child(item("menu-del", "Delete", "", true).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.menu = None;
                    this.delete_host(&a4, cx);
                },
            )))
            .into_any_element()
    }
}
