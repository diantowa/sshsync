//! sshsync desktop app: manage SSH hosts, networks and keys.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod input;
mod inspector;
mod model;
mod theme;
mod ui;
mod updater;
mod views;

use gpui::{
    App, Application, Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds,
    WindowOptions, actions, prelude::*, px, size,
};

actions!(sshsync, [Quit]);

fn main() {
    Application::new().run(|cx: &mut App| {
        theme::load_fonts(cx);
        input::bind_keys(cx);
        app::bind_keys(cx);
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_menus(vec![Menu {
            name: "sshsync".into(),
            items: vec![MenuItem::action("Quit sshsync", Quit)],
        }]);
        let bounds = Bounds::centered(None, size(px(1380.), px(860.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("sshsync".into()),
                ..Default::default()
            }),
            window_min_size: Some(size(px(1000.), px(620.))),
            ..Default::default()
        };
        let opened = match model::Model::open() {
            Ok(m) => cx
                .open_window(options, |window, cx| {
                    cx.new(|cx| app::SshSync::new(m, window, cx))
                })
                .map(|_| ()),
            Err(e) => cx
                .open_window(options, |_, cx| cx.new(|_| app::ErrorView(e)))
                .map(|_| ()),
        };
        opened.expect("failed to open the window");
        cx.on_window_closed(|cx| cx.quit()).detach();
        cx.activate(true);
    });
}
