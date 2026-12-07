//! Background update check against GitHub releases, and the sidebar notice.

use gpui::{AnyElement, Context, div, prelude::*, px};
use sshsync_core::update::{self, Release};

use crate::app::SshSync;
use crate::theme::*;
use crate::ui::*;

#[derive(Default)]
pub enum Upd {
    #[default]
    Idle,
    Available(Release),
    Downloading(Release),
    Failed(Release, String),
}

impl SshSync {
    /// Runs once at startup unless SSHSYNC_NO_UPDATE_CHECK is set.
    /// Being offline or rate limited is not worth bothering anyone about.
    pub fn check_for_update(&mut self, cx: &mut Context<Self>) {
        if update::auto_check_disabled() {
            return;
        }
        let task = cx.background_executor().spawn(async { update::check() });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(rel)) = task.await {
                this.update(cx, |this, cx| {
                    this.update = Upd::Available(rel);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    fn install_update(&mut self, cx: &mut Context<Self>) {
        let rel = match std::mem::take(&mut self.update) {
            Upd::Available(r) | Upd::Failed(r, _) => r,
            other => {
                self.update = other;
                return;
            }
        };
        let Some(asset) = rel.installer_asset().cloned() else {
            cx.open_url(&rel.page);
            self.update = Upd::Available(rel);
            return;
        };
        self.update = Upd::Downloading(rel);
        cx.notify();
        let dest = std::env::temp_dir().join(&asset.name);
        let task = cx.background_executor().spawn({
            let dest = dest.clone();
            async move { update::download(&asset, &dest, |_, _| {}) }
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| {
                let Upd::Downloading(rel) = std::mem::take(&mut this.update) else {
                    return;
                };
                match res.map_err(|e| e.to_string()).and_then(|_| launch(&dest)) {
                    Ok(()) if cfg!(windows) => cx.quit(),
                    Ok(()) => {
                        this.toast("Drag sshsync into Applications, then reopen it", false, cx);
                        this.update = Upd::Available(rel);
                    }
                    Err(e) => this.update = Upd::Failed(rel, e),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn render_update(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (rel, status) = match &self.update {
            Upd::Idle => return None,
            Upd::Available(r) => (r, None),
            Upd::Downloading(r) => (r, Some("Downloading...".to_string())),
            Upd::Failed(r, e) => (r, Some(format!("Update failed: {e}"))),
        };
        let busy = matches!(self.update, Upd::Downloading(_));
        let can_install = rel.installer_asset().is_some();
        let page = rel.page.clone();
        Some(
            div()
                .mx(px(8.))
                .mb(px(8.))
                .p(px(10.))
                .rounded(px(10.))
                .border_1()
                .border_color(accent().opacity(0.45))
                .bg(accent().opacity(0.08))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(dot(accent(), 7.))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(text())
                                .child(format!("sshsync {} is available", rel.version)),
                        ),
                )
                .children(status.map(|s| {
                    div()
                        .text_size(px(11.5))
                        .text_color(if busy { muted() } else { red() })
                        .child(s)
                }))
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .when(can_install && !busy, |d| {
                            d.child(
                                primary("upd-install", "Install").on_click(
                                    cx.listener(|this, _, _, cx| this.install_update(cx)),
                                ),
                            )
                        })
                        .child(
                            btn("upd-notes", "What's new")
                                .on_click(move |_, _, cx| cx.open_url(&page)),
                        ),
                )
                .into_any_element(),
        )
    }
}

/// Opens the downloaded installer: the setup wizard on Windows, the disk image on macOS.
fn launch(path: &std::path::Path) -> Result<(), String> {
    let res = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(path).spawn()
    } else {
        std::process::Command::new(path).spawn()
    };
    res.map(drop)
        .map_err(|e| format!("cannot start {}: {e}", path.display()))
}
