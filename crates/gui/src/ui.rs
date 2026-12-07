//! Small building blocks shared by every panel.

use gpui::{Div, ElementId, Hsla, SharedString, Stateful, div, prelude::*, px};

use crate::theme::*;

pub fn eid(s: impl Into<String>) -> ElementId {
    ElementId::Name(SharedString::from(s.into()))
}

/// Ghost button.
pub fn btn(id: impl Into<String>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(eid(id))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(px(30.))
        .px(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(line())
        .text_size(px(12.5))
        .text_color(text())
        .cursor_pointer()
        .hover(|s| s.bg(hover()))
        .child(label.into())
}

/// Filled orange button.
pub fn primary(id: impl Into<String>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(eid(id))
        .flex()
        .items_center()
        .justify_center()
        .h(px(30.))
        .px(px(14.))
        .rounded(px(8.))
        .bg(accent())
        .text_size(px(12.5))
        .heading_strong()
        .text_color(gpui::white())
        .cursor_pointer()
        .hover(|s| s.opacity(0.9))
        .child(label.into())
}

/// Text button for destructive actions.
pub fn danger(id: impl Into<String>, label: impl Into<SharedString>) -> Stateful<Div> {
    btn(id, label)
        .text_color(red())
        .border_color(red().opacity(0.4))
}

/// Selectable chip.
pub fn chip(id: impl Into<String>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    div()
        .id(eid(id))
        .flex()
        .items_center()
        .gap(px(5.))
        .h(px(26.))
        .px(px(10.))
        .rounded(px(13.))
        .border_1()
        .text_size(px(12.))
        .cursor_pointer()
        .when(on, |d| {
            d.bg(accent().opacity(0.16))
                .border_color(accent())
                .text_color(text())
        })
        .when(!on, |d| {
            d.border_color(line())
                .text_color(muted())
                .hover(|s| s.bg(hover()))
        })
        .child(label.into())
}

/// Inspector segment: a titled group.
pub fn seg(title: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(14.))
        .rounded(px(12.))
        .bg(card())
        .border_1()
        .border_color(line())
        .child(caption(title))
}

/// Small uppercase caption.
pub fn caption(t: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(10.5))
        .heading_strong()
        .text_color(faint())
        .child(t.into().to_uppercase())
}

pub fn note(t: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(17.))
        .text_color(muted())
        .child(t.into())
}

pub fn dot(color: Hsla, size: f32) -> Div {
    div().flex_none().size(px(size)).rounded(px(size)).bg(color)
}

pub fn pill(t: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .px(px(7.))
        .h(px(18.))
        .flex()
        .items_center()
        .rounded(px(9.))
        .bg(hover())
        .text_size(px(11.))
        .text_color(muted())
        .child(t.into())
}

/// A row with a label on the left and a switch on the right.
pub fn toggle(id: impl Into<String>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    div()
        .id(eid(id))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .min_h(px(28.))
        .cursor_pointer()
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_size(px(12.5))
                .text_color(text())
                .child(label.into()),
        )
        .child(
            div()
                .flex_none()
                .w(px(32.))
                .h(px(18.))
                .rounded(px(9.))
                .p(px(2.))
                .flex()
                .when(on, |d| d.bg(accent()).justify_end())
                .when(!on, |d| d.bg(line()))
                .child(div().size(px(14.)).rounded(px(7.)).bg(gpui::white())),
        )
}

/// Key/value line in an info block.
pub fn kv(k: impl Into<SharedString>, v: impl Into<SharedString>, mono: bool) -> Div {
    div()
        .flex()
        .gap(px(10.))
        .text_size(px(12.))
        .child(
            div()
                .w(px(84.))
                .flex_none()
                .text_color(faint())
                .child(k.into()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_color(text())
                .when(mono, |d| d.font_family(MONO).text_size(px(11.5)))
                .child(v.into()),
        )
}
