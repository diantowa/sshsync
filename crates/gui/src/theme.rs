//! Colors and fonts. Dark base with one dominant orange accent.

use std::borrow::Cow;

use gpui::{App, FontWeight, Hsla, Styled, rgb};

// Brand typography (diantowa.com), bundled so every platform looks the same.
// Questrial only ships a 400 weight, so anything emphasised uses Outfit
// instead of a synthesized bold.
/// Body text.
pub const UI: &str = "Questrial";
/// Titles and emphasised labels.
pub const DISPLAY: &str = "Outfit";
/// The "sshsync" wordmark.
pub const WORDMARK: &str = "Sora";
/// Addresses, key names, code.
pub const MONO: &str = "Lilex";

/// Registers the bundled fonts. Call once before opening a window.
pub fn load_fonts(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/Questrial-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Outfit-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Outfit-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Sora-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Lilex-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Lilex-Medium.ttf")),
    ];
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("sshsync: could not load bundled fonts: {e}");
    }
}

/// Typography presets on top of the base UI font.
pub trait Type: Styled + Sized {
    /// Outfit Medium: section labels, list rows.
    fn heading(self) -> Self {
        self.font_family(DISPLAY).font_weight(FontWeight::MEDIUM)
    }
    /// Outfit SemiBold: titles, names, buttons.
    fn heading_strong(self) -> Self {
        self.font_family(DISPLAY).font_weight(FontWeight::SEMIBOLD)
    }
    /// Sora SemiBold: the product name.
    fn wordmark(self) -> Self {
        self.font_family(WORDMARK).font_weight(FontWeight::SEMIBOLD)
    }
    /// Lilex Medium: emphasised monospace.
    fn mono_strong(self) -> Self {
        self.font_family(MONO).font_weight(FontWeight::MEDIUM)
    }
}

impl<T: Styled> Type for T {}

fn c(x: u32) -> Hsla {
    rgb(x).into()
}

/// App background behind the panels.
pub fn bg() -> Hsla {
    c(0x0f1012)
}
/// Sidebar and inspector.
pub fn panel() -> Hsla {
    c(0x151619)
}
/// Workspace behind nodes.
pub fn canvas() -> Hsla {
    c(0x0c0d0f)
}
pub fn card() -> Hsla {
    c(0x1b1d21)
}
pub fn field() -> Hsla {
    c(0x111214)
}
pub fn hover() -> Hsla {
    c(0x24272c)
}
pub fn line() -> Hsla {
    c(0x2b2e34)
}
pub fn text() -> Hsla {
    c(0xeceef1)
}
pub fn muted() -> Hsla {
    c(0xa0a5ad)
}
pub fn faint() -> Hsla {
    c(0x646a73)
}
pub fn accent() -> Hsla {
    c(0xff5b1f)
}
pub fn green() -> Hsla {
    c(0x3ccf7a)
}
pub fn red() -> Hsla {
    c(0xff4d5e)
}

/// A stable color per key name, so hosts sharing a key show the same badge color.
pub fn key_color(name: &str) -> Hsla {
    const PALETTE: [u32; 6] = [0xff8a4c, 0x4cc3ff, 0xb68cff, 0x5fe0b0, 0xff6fae, 0xffd04c];
    let h = name
        .bytes()
        .fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    c(PALETTE[h as usize % PALETTE.len()])
}
