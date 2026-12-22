//! Colours and density: the core's colour presets (project and member
//! colours), `config.toml`'s `[theme]` roles, and the gpui-component theme
//! the panes are drawn with (dark or light, as `ThemeVm.dark` says).
//!
//! Everything here is appearance; which colour a project or member has is
//! the core's (`ChipVm.color`, `SourceEntryVm.color`).

use gpui::{App, Hsla, Pixels, Rgba, Window, px, rgb};
use gpui_component::{Theme, ThemeMode, input::CursorBlink};
use iwilldo_config::{Color, NamedColor};

/// The base text size: dense (PLAN §5 "dense and calm").
pub const FONT_SIZE: Pixels = px(13.);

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

/// The colours the panes use beyond gpui-component's theme: the nature
/// markers and the overdue text.
#[derive(Clone, Copy, Debug)]
pub struct Marks {
    /// "Must do" (the fork's red).
    pub must: Hsla,
    /// "Nice to do" (the fork's green).
    pub nice: Hsla,
}

impl Marks {
    pub fn new(theme: &iwilldo_config::Theme, dark: bool) -> Marks {
        Marks {
            must: config_color(theme.must, dark)
                .unwrap_or_else(|| rgb(pick(dark, 0xd14d41, 0xe5655a)).into()),
            nice: config_color(theme.nice, dark)
                .unwrap_or_else(|| rgb(pick(dark, 0x3d8c40, 0x6bbf59)).into()),
        }
    }
}

/// Switches gpui-component's theme to dark or light and applies the
/// config's colour roles and the dense sizes on top. `steady` stops the
/// caret blinking (the screenshot runs, so captures are repeatable).
pub fn apply(
    dark: bool,
    config: &iwilldo_config::Theme,
    steady: bool,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        window,
        cx,
    );
    let accent = config_color(config.accent, dark);
    let muted = config_color(config.muted, dark);
    let danger = config_color(config.danger, dark);
    Theme::update(cx, |theme| {
        theme.font_size = FONT_SIZE;
        theme.radius = px(4.);
        theme.radius_lg = px(6.);
        theme.shadow = false;
        if steady {
            theme.cursor_blink = CursorBlink::steady();
        }
        if let Some(accent) = accent {
            theme.primary = accent;
            theme.ring = accent;
            theme.caret = accent;
            theme.list_active_border = accent;
            theme.list_active = accent.opacity(0.18);
            theme.drag_border = accent;
            theme.drop_target = accent.opacity(0.15);
        }
        if let Some(muted) = muted {
            theme.muted_foreground = muted;
        }
        if let Some(danger) = danger {
            theme.danger = danger;
        }
        // A destructive button is a solid danger fill with white text: the
        // theme's own is a pale tint that reads as disabled (review D7).
        // (At most half lightness, so white text keeps a 4.5:1 contrast.)
        let fill = Hsla {
            l: theme.danger.l.min(0.5),
            ..theme.danger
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
