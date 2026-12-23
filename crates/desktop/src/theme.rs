//! Colours, font and density: the core's colour presets (project and member
//! colours), and the active theme (`ThemeVm.palette`, with `config.toml`'s
//! `[theme]` roles on top) as the panes' [`Shades`] and gpui-component's
//! theme.
//!
//! Everything here is appearance; which colour a project or member has is
//! the core's (`ChipVm.color`, `SourceEntryVm.color`).

use std::borrow::Cow;

use gpui::{App, Hsla, Pixels, Rgba, SharedString, Window, px, rgb};
use gpui_component::{Theme, ThemeMode, input::CursorBlink};
use iwilldo_config::{Color, NamedColor};
use iwilldo_core::view_model::{PaletteVm, ThemeVm};

/// The base text size: dense (PLAN §5 "dense and calm"), a step up from a
/// proportional face's 13 because Consolas runs small.
pub const FONT_SIZE: Pixels = px(14.);

/// A colour preset key (`red orange yellow green teal blue purple pink`, the
/// core's project and member colours) or `#rrggbb`, for the dark or light
/// theme. `None` for anything else (no colour).
pub fn preset(key: &str, dark: bool) -> Option<Hsla> {
    let hex = match key {
        "red" => pick(dark, 0xdc2626, 0xf87171),
        "orange" => pick(dark, 0xea580c, 0xfb923c),
        "yellow" => pick(dark, 0xca8a04, 0xfacc15),
        "green" => pick(dark, 0x16a34a, 0x4ade80),
        "teal" => pick(dark, 0x0d9488, 0x2dd4bf),
        "blue" => pick(dark, 0x2563eb, 0x60a5fa),
        "purple" => pick(dark, 0x9333ea, 0xc084fc),
        "pink" => pick(dark, 0xdb2777, 0xf472b6),
        other => return parse_hex(other),
    };
    Some(rgb(hex).into())
}

fn pick(dark: bool, light: u32, dark_hex: u32) -> u32 {
    if dark { dark_hex } else { light }
}

/// `#rrggbb`.
pub fn parse_hex(raw: &str) -> Option<Hsla> {
    let hex = raw.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(rgb(value).into())
}

/// The preset keys, in the order the core offers them.
pub const PRESETS: [&str; 8] = [
    "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink",
];

/// A `config.toml` colour as a GUI colour (`None`: the theme's own).
pub fn config_color(color: Color, dark: bool) -> Option<Hsla> {
    match color {
        Color::Default => None,
        Color::Rgb(r, g, b) => Some(
            Rgba {
                r: f32::from(r) / 255.,
                g: f32::from(g) / 255.,
                b: f32::from(b) / 255.,
                a: 1.,
            }
            .into(),
        ),
        Color::Named(named) => Some(rgb(named_hex(named, dark)).into()),
    }
}

/// The 16 terminal colours, as a GUI palette for each theme.
fn named_hex(named: NamedColor, dark: bool) -> u32 {
    use NamedColor::*;
    match named {
        Black => pick(dark, 0x1f2328, 0x3b4048),
        Red => pick(dark, 0xc8372d, 0xe5534b),
        Green => pick(dark, 0x1a7f37, 0x57ab5a),
        Yellow => pick(dark, 0x9a6700, 0xc69026),
        Blue => pick(dark, 0x0969da, 0x539bf5),
        Magenta => pick(dark, 0x8250df, 0xb083f0),
        Cyan => pick(dark, 0x1b7c83, 0x39c5cf),
        White => pick(dark, 0x6e7781, 0xadbac7),
        BrightBlack => pick(dark, 0x57606a, 0x768390),
        BrightRed => pick(dark, 0xa40e26, 0xff938a),
        BrightGreen => pick(dark, 0x2da44e, 0x6bc46d),
        BrightYellow => pick(dark, 0xbf8700, 0xdaaa3f),
        BrightBlue => pick(dark, 0x218bff, 0x6cb6ff),
        BrightMagenta => pick(dark, 0xa475f9, 0xdcbdfb),
        BrightCyan => pick(dark, 0x3192aa, 0x56d4dd),
        BrightWhite => pick(dark, 0x8c959f, 0xcdd9e5),
    }
}

/// The bundled monospace face, for machines without Consolas (licence in
/// `crates/desktop/fonts/`).
pub const BUNDLED_FONT: &str = "Inconsolata";

/// Registers the bundled face with the app's text system.
///
/// # Errors
/// If the text system refuses it (the system's fallback font is used then).
pub fn load_fonts(cx: &App) -> Result<(), String> {
    let fonts = vec![
        Cow::Borrowed(include_bytes!("../fonts/Inconsolata-Regular.ttf").as_slice()),
        Cow::Borrowed(include_bytes!("../fonts/Inconsolata-Bold.ttf").as_slice()),
    ];
    cx.text_system()
        .add_fonts(fonts)
        .map_err(|e| format!("the bundled font did not load: {e}"))
}

/// The interface font: the config's, else the system's Consolas, else the
/// bundled one. `steady` (screenshots) skips the system's, so captures don't
/// depend on the machine.
fn font_family(config: &iwilldo_config::Theme, steady: bool, cx: &App) -> SharedString {
    if let Some(font) = &config.font {
        return font.clone().into();
    }
    let consolas = "Consolas";
    if !steady
        && cx
            .text_system()
            .all_font_names()
            .iter()
            .any(|n| n == consolas)
    {
        return consolas.into();
    }
    BUNDLED_FONT.into()
}

/// The base text size: `[theme] font_size`, else [`FONT_SIZE`].
pub(crate) fn font_size(config: &iwilldo_config::Theme) -> Pixels {
    config
        .font_size
        .map_or(FONT_SIZE, |size| px(f32::from(size)))
}

/// `size`, a length at [`FONT_SIZE`], at the text size in use.
pub fn em(size: f32, cx: &App) -> Pixels {
    let scale = f32::from(Theme::global(cx).font_size) / f32::from(FONT_SIZE);
    px((size * scale).round())
}

/// The active theme's colours, parsed: the palette of the view model with
/// `config.toml`'s roles on top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shades {
    /// Behind the panes: the top bar and the status bar.
    pub window: Hsla,
    pub tree: Hsla,
    pub lists: Hsla,
    pub plan: Hsla,
    pub detail: Hsla,
    /// Popups and dialogs.
    pub popup: Hsla,
    /// A task's block, and its states.
    pub card: Hsla,
    pub card_hover: Hsla,
    pub card_selected: Hsla,
    /// The focused task's block, if the config sets one (the accent ring
    /// marks it otherwise).
    pub card_focused: Option<Hsla>,
    pub border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub danger: Hsla,
    /// "Must do" and "nice to do".
    pub must: Hsla,
    pub nice: Hsla,
}

impl Shades {
    pub fn new(palette: &PaletteVm, config: &iwilldo_config::Theme, dark: bool) -> Shades {
        let hex = |raw: &str| {
            parse_hex(raw).unwrap_or_else(|| {
                debug_assert!(false, "not a #rrggbb colour: {raw}");
                gpui::black()
            })
        };
        let role = |color: Color, own: &str| config_color(color, dark).unwrap_or_else(|| hex(own));
        let accent = role(config.accent, &palette.accent);
        Shades {
            window: hex(&palette.window),
            tree: hex(&palette.tree),
            lists: hex(&palette.lists),
            plan: hex(&palette.plan),
            detail: hex(&palette.detail),
            popup: hex(&palette.popup),
            card: hex(&palette.card),
            card_hover: hex(&palette.card_hover),
            card_selected: role(config.selection, &palette.card_selected),
            card_focused: config_color(config.focus, dark),
            border: hex(&palette.border),
            text: hex(&palette.text),
            muted: role(config.muted, &palette.muted),
            accent,
            on_accent: match config_color(config.accent, dark) {
                Some(accent) => readable_on(accent),
                None => hex(&palette.on_accent),
            },
            danger: role(config.danger, &palette.danger),
            must: role(config.must, &palette.must),
            nice: role(config.nice, &palette.nice),
        }
    }

    pub fn of(theme: &ThemeVm, config: &iwilldo_config::Theme) -> Shades {
        Shades::new(&theme.palette, config, theme.dark)
    }
}

/// The relative luminance of a colour (WCAG).
fn luminance(color: Hsla) -> f32 {
    let rgb = Rgba::from(color);
    let linear = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
}

/// Black or white, whichever reads better on `fill`.
pub fn readable_on(fill: Hsla) -> Hsla {
    // Equal contrast with black and white lies at 0.179.
    if luminance(fill) > 0.179 {
        rgb(0x141414).into()
    } else {
        gpui::white()
    }
}

/// `color` a step darker (or lighter, on a dark theme), for a pressed or
/// hovered control.
fn step(color: Hsla, by: f32) -> Hsla {
    Hsla {
        l: (color.l + by).clamp(0., 1.),
        ..color
    }
}

/// Draws gpui-component's controls in the theme's colours, with the config's
/// font and the dense sizes. `steady` stops the caret blinking and pins the
/// font (the screenshot runs, so captures are repeatable). Returns the
/// colours for the panes.
pub fn apply(
    vm: &ThemeVm,
    config: &iwilldo_config::Theme,
    steady: bool,
    window: Option<&mut Window>,
    cx: &mut App,
) -> Shades {
    let mode = if vm.dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, window, cx);
    let shades = Shades::of(vm, config);
    let family = font_family(config, steady, cx);
    let toward = if vm.dark { 0.05 } else { -0.05 };
    Theme::update(cx, |theme| {
        theme.font_family = family.clone();
        theme.mono_font_family = family;
        theme.font_size = font_size(config);
        theme.radius = px(5.);
        theme.radius_lg = px(8.);
        theme.shadow = false;
        if steady {
            theme.cursor_blink = CursorBlink::steady();
        }

        let s = shades;
        theme.background = s.window;
        theme.foreground = s.text;
        theme.muted = s.card_hover;
        theme.muted_foreground = s.muted;
        theme.border = s.border;
        theme.input = s.border;
        theme.window_border = s.border;
        theme.popover = s.popup;
        theme.popover_foreground = s.text;
        theme.accent = s.card_hover;
        theme.accent_foreground = s.text;
        theme.group_box = s.card;
        theme.group_box_foreground = s.text;
        theme.description_list_label = s.card;
        theme.description_list_label_foreground = s.text;

        let (hover, active) = (step(s.accent, toward), step(s.accent, -toward));
        theme.primary = s.accent;
        theme.primary_foreground = s.on_accent;
        theme.primary_hover = hover;
        theme.primary_active = active;
        theme.button_primary = s.accent;
        theme.button_primary_foreground = s.on_accent;
        theme.button_primary_hover = hover;
        theme.button_primary_active = active;
        theme.link = s.accent;
        theme.link_hover = hover;
        theme.link_active = active;
        theme.ring = s.accent;
        theme.caret = s.accent;
        theme.drag_border = s.accent;
        theme.drop_target = s.accent.opacity(0.15);
        theme.selection = s.accent.opacity(0.35);
        theme.progress_bar = s.accent;
        theme.slider_bar = s.accent;
        theme.slider_thumb = s.text;
        theme.switch = s.border;
        theme.switch_thumb = s.text;

        theme.button = s.card;
        theme.button_foreground = s.text;
        theme.button_hover = s.card_hover;
        theme.button_active = s.card_selected;
        theme.secondary = s.card;
        theme.secondary_foreground = s.text;
        theme.secondary_hover = s.card_hover;
        theme.secondary_active = s.card_selected;
        theme.button_secondary = s.card;
        theme.button_secondary_foreground = s.text;
        theme.button_secondary_hover = s.card_hover;
        theme.button_secondary_active = s.card_selected;

        theme.colors.list = s.lists;
        theme.list_even = s.lists;
        theme.list_head = s.lists;
        theme.list_hover = s.card_hover;
        theme.list_active = s.card_selected;
        theme.list_active_border = s.accent;
        theme.sidebar = s.tree;
        theme.sidebar_foreground = s.text;
        theme.sidebar_border = s.border;
        theme.sidebar_accent = s.card_selected;
        theme.sidebar_accent_foreground = s.text;
        theme.sidebar_primary = s.accent;
        theme.sidebar_primary_foreground = s.on_accent;
        theme.title_bar = s.window;
        theme.title_bar_border = s.border;
        theme.status_bar = s.window;
        theme.status_bar_border = s.border;
        theme.tab = s.window;
        theme.tab_bar = s.window;
        theme.tab_active = s.card;
        theme.tab_foreground = s.muted;
        theme.tab_active_foreground = s.text;
        theme.skeleton = s.card;
        theme.scrollbar = gpui::transparent_black();
        theme.scrollbar_thumb = s.muted.opacity(0.45);
        theme.scrollbar_thumb_hover = s.muted.opacity(0.75);
        theme.overlay = gpui::black().opacity(if vm.dark { 0.55 } else { 0.3 });

        theme.danger = s.danger;
        theme.danger_foreground = readable_on(s.danger);
        theme.danger_hover = step(s.danger, toward);
        theme.danger_active = step(s.danger, -toward);
        // A destructive button is a solid danger fill with white text: the
        // theme's own is a pale tint that reads as disabled (review D7).
        // (At most half lightness, so white text keeps a 4.5:1 contrast.)
        let fill = Hsla {
            l: s.danger.l.min(0.45),
            s: s.danger.s.min(0.7),
            ..s.danger
        };
        theme.button_danger = fill;
        theme.button_danger_hover = Hsla {
            l: fill.l * 0.9,
            ..fill
        };
        theme.button_danger_active = Hsla {
            l: fill.l * 0.8,
            ..fill
        };
        theme.button_danger_foreground = gpui::white();
    });
    shades
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_hex_resolve_and_others_do_not() {
        for key in PRESETS {
            assert!(preset(key, false).is_some(), "{key}");
            assert!(preset(key, true).is_some(), "{key}");
            assert_ne!(preset(key, false), preset(key, true), "{key}");
        }
        assert_eq!(preset("#ff0000", false), Some(rgb(0xff0000).into()));
        assert_eq!(preset("#ff00", false), None);
        assert_eq!(preset("mauve", true), None);
        assert_eq!(preset("", true), None);
    }

    #[test]
    fn config_colours_resolve() {
        assert_eq!(config_color(Color::Default, true), None);
        assert_eq!(
            config_color(Color::Rgb(255, 0, 0), false),
            Some(rgb(0xff0000).into())
        );
        assert!(config_color(Color::Named(NamedColor::Blue), true).is_some());
    }
}
