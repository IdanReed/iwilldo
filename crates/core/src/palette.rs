//! The colour themes (docs/layout.md §Themes), the same in every shell.
//! Shells never derive a text colour of their own, so the contrast tests
//! here hold on screen.

use crate::event::PaletteName;
use crate::view_model::PaletteVm;

pub const NAMES: [PaletteName; 8] = [
    PaletteName::ClaudeDark,
    PaletteName::GruvboxDark,
    PaletteName::VsCodeDark,
    PaletteName::TokyoNight,
    PaletteName::CatppuccinMocha,
    PaletteName::ClaudeLight,
    PaletteName::GruvboxLight,
    PaletteName::GithubLight,
];

/// The default theme for a dark or a light screen.
pub fn default_name(dark: bool) -> PaletteName {
    if dark {
        PaletteName::ClaudeDark
    } else {
        PaletteName::ClaudeLight
    }
}

pub fn is_dark(name: PaletteName) -> bool {
    !matches!(
        name,
        PaletteName::ClaudeLight | PaletteName::GruvboxLight | PaletteName::GithubLight
    )
}

pub fn label(name: PaletteName) -> &'static str {
    match name {
        PaletteName::ClaudeDark => "Claude Dark",
        PaletteName::GruvboxDark => "Gruvbox Dark",
        PaletteName::VsCodeDark => "VS Code Dark",
        PaletteName::TokyoNight => "Tokyo Night",
        PaletteName::CatppuccinMocha => "Catppuccin Mocha",
        PaletteName::ClaudeLight => "Claude Light",
        PaletteName::GruvboxLight => "Gruvbox Light",
        PaletteName::GithubLight => "GitHub Light",
    }
}

/// How a theme is stored on the device.
pub(crate) fn pref_name(name: PaletteName) -> &'static str {
    match name {
        PaletteName::ClaudeDark => "claude_dark",
        PaletteName::GruvboxDark => "gruvbox_dark",
        PaletteName::VsCodeDark => "vs_code_dark",
        PaletteName::TokyoNight => "tokyo_night",
        PaletteName::CatppuccinMocha => "catppuccin_mocha",
        PaletteName::ClaudeLight => "claude_light",
        PaletteName::GruvboxLight => "gruvbox_light",
        PaletteName::GithubLight => "github_light",
    }
}

pub(crate) fn from_pref(value: &str) -> Option<PaletteName> {
    NAMES.into_iter().find(|&name| pref_name(name) == value)
}

pub fn palette(name: PaletteName) -> PaletteVm {
    // window tree lists plan detail popup | card hover selected | border
    // text muted | accent on_accent | danger must nice
    let c: [u32; 17] = match name {
        PaletteName::ClaudeDark => [
            0x141414, 0x1f1f1f, 0x191919, 0x242424, 0x1f1f1f, 0x2b2b2b, 0x333333, 0x3d3d3d,
            0x4a352c, 0x454545, 0xf2f0ea, 0xb8b5ac, 0xe08a6b, 0x191919, 0xf58a80, 0xf58a80,
            0x8fcf7c,
        ],
        PaletteName::GruvboxDark => [
            0x1d2021, 0x282828, 0x222526, 0x2e2c2b, 0x282828, 0x3c3836, 0x3c3836, 0x504945,
            0x5a4526, 0x665c54, 0xfbf1c7, 0xd5c4a1, 0xfabd2f, 0x1d2021, 0xffa294, 0xffa294,
            0xb8bb26,
        ],
        PaletteName::VsCodeDark => [
            0x181818, 0x1b1b1b, 0x1f1f1f, 0x262627, 0x1b1b1b, 0x2d2d30, 0x313135, 0x3c3c41,
            0x04395e, 0x454549, 0xf0f0f0, 0xb4b4b4, 0x5cb3ff, 0x101010, 0xf9918a, 0xf9918a,
            0x89d185,
        ],
        PaletteName::TokyoNight => [
            0x13141c, 0x16161e, 0x1a1b26, 0x212331, 0x16161e, 0x292d41, 0x2b2f45, 0x363b56,
            0x3a3f73, 0x444b6a, 0xe4e9ff, 0xb0b9de, 0x7dcfff, 0x16161e, 0xff9cb0, 0xff9cb0,
            0x9ece6a,
        ],
        PaletteName::CatppuccinMocha => [
            0x11111b, 0x181825, 0x1e1e2e, 0x26263a, 0x181825, 0x313244, 0x33354a, 0x414460,
            0x4a3d66, 0x585b70, 0xe6ebfa, 0xb8c0de, 0xcba6f7, 0x11111b, 0xf59bb5, 0xf59bb5,
            0xa6e3a1,
        ],
        PaletteName::ClaudeLight => [
            0xe8e6dc, 0xf0eee6, 0xf7f5ee, 0xebe8dd, 0xf0eee6, 0xffffff, 0xffffff, 0xfbf3ee,
            0xf8e0d5, 0xcfcbbd, 0x1a1a18, 0x55534c, 0xa84a28, 0xffffff, 0xb3261e, 0xb3261e,
            0x2f6f2d,
        ],
        PaletteName::GruvboxLight => [
            0xe6d5a8, 0xf2e5bc, 0xfbf1c7, 0xebdbb2, 0xf2e5bc, 0xfffbe6, 0xfffbe6, 0xfdf3cf,
            0xf6dca0, 0xd0bd8f, 0x282828, 0x504945, 0x8a4a05, 0xffffff, 0x9d0006, 0x9d0006,
            0x5a5a0a,
        ],
        PaletteName::GithubLight => [
            0xdfe4ea, 0xebeef2, 0xf3f5f8, 0xe4e9ef, 0xebeef2, 0xffffff, 0xffffff, 0xf1f6fd,
            0xd6e8ff, 0xc4ccd6, 0x1f2328, 0x4d5661, 0x0757b8, 0xffffff, 0xb3202c, 0xb3202c,
            0x1a6b2f,
        ],
    };
    let hex = |i: usize| format!("#{:06x}", c[i]);
    PaletteVm {
        window: hex(0),
        tree: hex(1),
        lists: hex(2),
        plan: hex(3),
        detail: hex(4),
        popup: hex(5),
        card: hex(6),
        card_hover: hex(7),
        card_selected: hex(8),
        border: hex(9),
        text: hex(10),
        muted: hex(11),
        accent: hex(12),
        on_accent: hex(13),
        danger: hex(14),
        must: hex(15),
        nice: hex(16),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(hex: &str) -> f64 {
        let value = u32::from_str_radix(&hex[1..], 16).unwrap();
        let channel = |shift: u32| {
            let c = f64::from((value >> shift) & 0xff) / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Text reads easily (WCAG AAA) and everything else at least AA, on
    /// every surface it is drawn on.
    #[test]
    fn every_palette_reads_well() {
        let mut bad = Vec::new();
        for name in NAMES {
            {
                let p = palette(name);
                let mut need = |what: &str, a: &str, b: &str, min: f64| {
                    let c = contrast(a, b);
                    if c < min {
                        bad.push(format!("{name:?} {what}: {c:.2} < {min}"));
                    }
                };
                for (on, surface) in [
                    ("window", &p.window),
                    ("tree", &p.tree),
                    ("lists", &p.lists),
                    ("plan", &p.plan),
                    ("detail", &p.detail),
                    ("popup", &p.popup),
                    ("card", &p.card),
                    ("hover", &p.card_hover),
                    ("selected", &p.card_selected),
                ] {
                    need(&format!("text on {on}"), &p.text, surface, 7.);
                    need(&format!("muted on {on}"), &p.muted, surface, 4.5);
                    need(&format!("danger on {on}"), &p.danger, surface, 4.5);
                    need(&format!("accent on {on}"), &p.accent, surface, 4.);
                    need(&format!("must on {on}"), &p.must, surface, 3.);
                    need(&format!("nice on {on}"), &p.nice, surface, 3.);
                }
                need("button text", &p.on_accent, &p.accent, 4.5);
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// The panes differ from their neighbours and a task's block from its
    /// pane.
    #[test]
    fn panes_and_cards_are_told_apart() {
        let mut bad = Vec::new();
        for name in NAMES {
            {
                let p = palette(name);
                let mut need = |what: &str, a: &str, b: &str, min: f64| {
                    let c = contrast(a, b);
                    if c < min {
                        bad.push(format!("{name:?} {what}: {c:.3} < {min}"));
                    }
                };
                need("tree and lists", &p.tree, &p.lists, 1.04);
                need("lists and plan", &p.lists, &p.plan, 1.07);
                need("card on lists", &p.card, &p.lists, 1.07);
                need("card on plan", &p.card, &p.plan, 1.15);
                need("selected and card", &p.card_selected, &p.card, 1.07);
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }
}
