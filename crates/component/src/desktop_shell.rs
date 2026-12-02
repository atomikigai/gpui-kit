//! Theme and accessibility helpers for the Cortana desktop shell preset.

use crate::{ActiveTheme, Theme, tooltip::Tooltip};
use gpui::{AnyView, Role, SharedString, StatefulInteractiveElement, Window};
use gpui::{App, BoxShadow, Hsla, point, px, rgb, rgba};

struct Palette {
    bg: u32,
    side: u32,
    surface: u32,
    border: u32,
    border_strong: u32,
    text: u32,
    text_2: u32,
    text_3: u32,
    /// Translucent tokens, `add_bg`, `del_bg` and the shadows are RGBA; the rest RGB.
    hover: u32,
    active: u32,
    accent_soft: u32,
    accent_line: u32,
    ink: u32,
    ink_fg: u32,
    add_bg: u32,
    add_fg: u32,
    del_bg: u32,
    del_fg: u32,
    wait_fg: u32,
    code_bg: u32,
    shadow: [u32; 2],
}

const LIGHT: Palette = Palette {
    bg: 0xFBFBFA,
    side: 0xF4F4F3,
    surface: 0xFFFFFF,
    border: 0xE7E7E5,
    border_strong: 0xD4D4D2,
    text: 0x1B1B1A,
    text_2: 0x5C5C59,
    text_3: 0x74746F,
    hover: 0x0000000B,
    active: 0x00000013,
    accent_soft: 0x0000000E,
    accent_line: 0x00000033,
    ink: 0x1B1B1A,
    ink_fg: 0xFBFBFA,
    add_bg: 0xDFF6E2FF,
    add_fg: 0x337344,
    del_bg: 0xFFE7E4FF,
    del_fg: 0xA34945,
    wait_fg: 0xB7791F,
    code_bg: 0xF6F6F5,
    shadow: [0x00000014, 0x0000000F],
};

const DARK: Palette = Palette {
    bg: 0x161618,
    side: 0x101012,
    surface: 0x1D1D20,
    border: 0x29292D,
    border_strong: 0x3A3A40,
    text: 0xECECEE,
    text_2: 0xA6A6AD,
    text_3: 0x8C8C94,
    hover: 0xFFFFFF0D,
    active: 0xFFFFFF16,
    accent_soft: 0xFFFFFF17,
    accent_line: 0xFFFFFF47,
    ink: 0xE4E4E7,
    ink_fg: 0x111113,
    add_bg: 0x1F3A258C,
    add_fg: 0x82C38F,
    del_bg: 0x4D26238C,
    del_fg: 0xE88F87,
    wait_fg: 0xE3B261,
    code_bg: 0x141414,
    shadow: [0x00000080, 0x2C2C2CFF],
};

/// The tokens of the current mode, as colours.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct CortanaTokens {
    pub bg: Hsla,
    pub side: Hsla,
    pub surface: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text: Hsla,
    pub text_2: Hsla,
    pub text_3: Hsla,
    pub hover: Hsla,
    pub active: Hsla,
    pub accent_soft: Hsla,
    pub ink: Hsla,
    pub ink_fg: Hsla,
    pub add_bg: Hsla,
    pub add_fg: Hsla,
    pub del_bg: Hsla,
    pub del_fg: Hsla,
    pub wait_fg: Hsla,
    pub code_bg: Hsla,
    dark: bool,
    shadow: [Hsla; 2],
}

impl CortanaTokens {
    /// The tokens of the light or dark Cortana palette.
    pub fn new(dark: bool) -> Self {
        let palette = palette(dark);
        let solid = |value: u32| Hsla::from(rgb(value));
        let clear = |value: u32| Hsla::from(rgba(value));
        Self {
            bg: solid(palette.bg),
            side: solid(palette.side),
            surface: solid(palette.surface),
            border: solid(palette.border),
            border_strong: solid(palette.border_strong),
            text: solid(palette.text),
            text_2: solid(palette.text_2),
            text_3: solid(palette.text_3),
            hover: clear(palette.hover),
            active: clear(palette.active),
            accent_soft: clear(palette.accent_soft),
            ink: solid(palette.ink),
            ink_fg: solid(palette.ink_fg),
            add_bg: clear(palette.add_bg),
            add_fg: solid(palette.add_fg),
            del_bg: clear(palette.del_bg),
            del_fg: solid(palette.del_fg),
            wait_fg: solid(palette.wait_fg),
            code_bg: solid(palette.code_bg),
            dark,
            shadow: palette.shadow.map(clear),
        }
    }

    pub fn dark(&self) -> bool {
        self.dark
    }

    /// The floating shadow of menus, popovers and dialogs.
    pub fn shadow(&self) -> Vec<BoxShadow> {
        let [far, near] = self.shadow;
        let edge = if self.dark {
            // A one-pixel ring instead of a soft contact shadow.
            BoxShadow {
                color: near,
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(1.),
                inset: false,
            }
        } else {
            BoxShadow {
                color: near,
                offset: point(px(0.), px(1.)),
                blur_radius: px(2.),
                spread_radius: px(0.),
                inset: false,
            }
        };
        vec![
            BoxShadow {
                color: far,
                offset: point(px(0.), px(10.)),
                blur_radius: px(30.),
                spread_radius: px(0.),
                inset: false,
            },
            edge,
        ]
    }

    /// The lift and hairline ring of a selected time preset.
    pub fn ring(&self) -> Vec<BoxShadow> {
        let mut shadows = self.lift(0.2);
        shadows.push(BoxShadow {
            color: self.border,
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(1.),
            inset: false,
        });
        shadows
    }

    /// The small lift of a selected segment or tab.
    pub fn lift(&self, alpha: f32) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: gpui::black().opacity(alpha),
            offset: point(px(0.), px(1.)),
            blur_radius: px(2.),
            spread_radius: px(0.),
            inset: false,
        }]
    }
}

fn palette(dark: bool) -> &'static Palette {
    if dark { &DARK } else { &LIGHT }
}

/// The tokens of the active mode.
pub fn cortana_tokens(cx: &App) -> CortanaTokens {
    CortanaTokens::new(cx.theme().mode.is_dark())
}

/// Lays the palette of the current mode over the theme.
pub fn apply_cortana_theme(cx: &mut App) {
    Theme::update(cx, |theme| {
        let palette = palette(theme.mode.is_dark());
        let solid = |value: u32| Hsla::from(rgb(value));
        let clear = |value: u32| Hsla::from(rgba(value));
        let colors = &mut theme.colors;
        colors.background = solid(palette.bg);
        colors.foreground = solid(palette.text);
        colors.border = solid(palette.border);
        colors.input = solid(palette.border_strong);
        colors.ring = solid(palette.ink);
        colors.muted = clear(palette.hover);
        colors.muted_foreground = solid(palette.text_3);
        colors.accent = clear(palette.active);
        colors.accent_foreground = solid(palette.text);
        colors.secondary = clear(palette.active);
        colors.secondary_foreground = solid(palette.text);
        colors.secondary_hover = clear(palette.active);
        colors.popover = solid(palette.surface);
        colors.popover_foreground = solid(palette.text);
        colors.primary = solid(palette.ink);
        colors.primary_hover = solid(palette.ink).opacity(0.88);
        colors.primary_active = solid(palette.ink).opacity(0.8);
        colors.primary_foreground = solid(palette.ink_fg);
        colors.sidebar = solid(palette.side);
        colors.sidebar_foreground = solid(palette.text);
        colors.sidebar_border = solid(palette.border);
        colors.sidebar_accent = clear(palette.active);
        colors.sidebar_accent_foreground = solid(palette.text);
        colors.title_bar = solid(palette.side);
        colors.title_bar_border = solid(palette.border);
        colors.list_hover = clear(palette.hover);
        colors.list_active = clear(palette.active);
        colors.danger = solid(palette.del_fg);
        colors.success = solid(palette.add_fg);
        colors.selection = clear(palette.accent_line);
        colors.window_border = solid(palette.border);
    });
}

/// A tooltip with one line of text.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

/// Label and describe a control for assistive technology and tooltips.
pub trait Named: StatefulInteractiveElement + Sized {
    /// A button whose tooltip is also its name, as icon buttons need.
    fn labeled(self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.role(Role::Button)
            .aria_label(text.clone())
            .tooltip(tip(text))
    }

    /// A tooltip that describes an element named by what it shows.
    fn described(self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.aria_description(text.clone()).tooltip(tip(text))
    }

    /// A role and the name that goes with it.
    fn named(self, role: Role, label: impl Into<SharedString>) -> Self {
        self.role(role).aria_label(label)
    }
}

impl<T: StatefulInteractiveElement> Named for T {}
