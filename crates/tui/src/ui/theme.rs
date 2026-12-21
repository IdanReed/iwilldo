//! The TUI's palette: `[theme]` from `config.toml` over the terminal's own
//! colours (PLAN §5 "Look": the TUI follows the terminal palette by
//! default). Every role left at "default" uses a terminal attribute or one
//! of the 16 ANSI colours, so a light or dark terminal theme carries over.

use iwilldo_config::{Color as ConfigColor, Config, NamedColor, Theme};
use iwilldo_core::view_model::{ChipVm, NatureVm, SyncState};
use ratatui::style::{Color, Modifier, Style};

/// A config colour as a terminal colour (`None`: the terminal's default).
pub fn color(c: ConfigColor) -> Option<Color> {
    match c {
        ConfigColor::Default => None,
        ConfigColor::Rgb(r, g, b) => Some(Color::Rgb(r, g, b)),
        ConfigColor::Named(n) => Some(match n {
            NamedColor::Black => Color::Black,
            NamedColor::Red => Color::Red,
            NamedColor::Green => Color::Green,
            NamedColor::Yellow => Color::Yellow,
            NamedColor::Blue => Color::Blue,
            NamedColor::Magenta => Color::Magenta,
            NamedColor::Cyan => Color::Cyan,
            NamedColor::White => Color::Gray,
            NamedColor::BrightBlack => Color::DarkGray,
            NamedColor::BrightRed => Color::LightRed,
            NamedColor::BrightGreen => Color::LightGreen,
            NamedColor::BrightYellow => Color::LightYellow,
            NamedColor::BrightBlue => Color::LightBlue,
            NamedColor::BrightMagenta => Color::LightMagenta,
            NamedColor::BrightCyan => Color::LightCyan,
            NamedColor::BrightWhite => Color::White,
        }),
    }
}

/// The styles every part of the screen draws with.
pub struct Palette {
    accent: Option<Color>,
    muted: Option<Color>,
    danger: Color,
    must: Color,
    nice: Color,
    focus: Option<Color>,
    selection: Option<Color>,
    chip: Option<Color>,
    theme: Theme,
}

impl Palette {
    pub fn of(config: &Config) -> Palette {
        let theme = &config.theme;
        Palette {
            accent: color(theme.accent),
            muted: color(theme.muted),
            danger: color(theme.danger).unwrap_or(Color::Red),
            must: color(theme.must).unwrap_or(Color::Red),
            nice: color(theme.nice).unwrap_or(Color::Green),
            focus: color(theme.focus),
            selection: color(theme.selection),
            chip: color(theme.chip),
            theme: theme.clone(),
        }
    }

    /// Secondary text: subtitles, counts, done rows, hints.
    pub fn muted(&self) -> Style {
        match self.muted {
            Some(c) => Style::new().fg(c),
            None => Style::new().add_modifier(Modifier::DIM),
        }
    }

    /// Headings and today.
    pub fn accent(&self) -> Style {
        match self.accent {
            Some(c) => Style::new().fg(c).add_modifier(Modifier::BOLD),
            None => Style::new().add_modifier(Modifier::BOLD),
        }
    }

    /// Errors, overdue, destructive choices.
    pub fn danger(&self) -> Style {
        Style::new().fg(self.danger)
    }

    pub fn bold(&self) -> Style {
        Style::new().add_modifier(Modifier::BOLD)
    }

    /// The nature marker's colour (`None`: no marker).
    pub fn nature(&self, nature: NatureVm) -> Option<Color> {
        match nature {
            NatureVm::Red => Some(self.must),
            NatureVm::Green => Some(self.nice),
            NatureVm::Unknown => None,
        }
    }

    /// `style` as the focused row's.
    pub fn focused(&self, style: Style) -> Style {
        match self.focus {
            Some(c) => style.bg(c),
            None => style.add_modifier(Modifier::REVERSED),
        }
    }

    /// `style` as a selected row's.
    pub fn selected(&self, style: Style) -> Style {
        match self.selection {
            Some(c) => style.bg(c),
            None => style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        }
    }

    /// A colour the core sent (a preset key or `#rrggbb`).
    pub fn preset(&self, name: Option<&str>) -> Option<Color> {
        name.and_then(|n| self.theme.resolve(n)).and_then(color)
    }

    /// A chip: its own colour, else `[theme] chip`, else muted.
    pub fn chip(&self, chip: &ChipVm) -> Style {
        match self.preset(chip.color.as_deref()).or(self.chip) {
            Some(c) => Style::new().fg(c),
            None => self.muted(),
        }
    }

    /// The sync label's colour.
    pub fn sync(&self, state: SyncState) -> Style {
        match state {
            SyncState::Error | SyncState::SignedOut => self.danger(),
            SyncState::Offline => Style::new().fg(Color::Yellow),
            SyncState::Idle | SyncState::Syncing => self.muted(),
        }
    }
}
