//! The TUI's colours. On a truecolor terminal they are the core's theme
//! (`ThemeVm::palette`): each pane its shade, tasks as blocks. On others, or
//! with `[theme] terminal_colors`, they are the terminal's own: attributes
//! and the 16 ANSI colours, so a light or dark terminal theme carries over.
//! A role set under `[theme]` in `config.toml` wins over both.

use iwilldo_config::{Color as ConfigColor, Config, NamedColor, Presets, Theme};
use iwilldo_core::view_model::{ChipVm, NatureVm, PaletteVm, SyncState, ThemeVm};
use ratatui::{
    buffer::{Buffer, Cell},
    layout::Rect,
    style::{Color, Modifier, Style},
};

use crate::app::App;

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

/// `#rrggbb` from the core (anything else: the terminal's default).
pub fn hex(raw: &str) -> Color {
    match ConfigColor::parse(raw) {
        Some(c) => color(c).unwrap_or_default(),
        None => Color::Reset,
    }
}

/// A preset key as text on the theme's surfaces: bright on the dark ones,
/// deep on the light ones.
fn preset(name: &str, dark: bool) -> Option<Color> {
    let (on_light, on_dark) = match name {
        "red" => (0x00a8_1919, 0x00fd_b0b0),
        "orange" => (0x00a1_380b, 0x00fd_ba74),
        "yellow" => (0x007d_5104, 0x00fa_cc15),
        "green" => (0x0012_6a2f, 0x004a_de80),
        "teal" => (0x000e_645d, 0x002d_d4bf),
        "blue" => (0x001d_4ed8, 0x0093_c5fd),
        "purple" => (0x007e_22ce, 0x00d8_b4fe),
        "pink" => (0x00b0_1655, 0x00f9_a8d4),
        _ => return None,
    };
    Some(Color::from_u32(if dark { on_dark } else { on_light }))
}

/// A surface of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The dividers and the lines under the panes.
    Window,
    Tree,
    /// The lists, and the views over the panes.
    Lists,
    Plan,
    Detail,
    /// Dialogs.
    Popup,
}

/// The theme's backgrounds, borders and body text.
#[derive(Clone, Copy, Debug)]
struct Shades {
    dark: bool,
    window: Color,
    tree: Color,
    lists: Color,
    plan: Color,
    detail: Color,
    popup: Color,
    card: Color,
    border: Color,
    text: Color,
    on_accent: Color,
}

impl Shades {
    fn of(vm: &ThemeVm) -> Shades {
        let p = &vm.palette;
        Shades {
            dark: vm.dark,
            window: hex(&p.window),
            tree: hex(&p.tree),
            lists: hex(&p.lists),
            plan: hex(&p.plan),
            detail: hex(&p.detail),
            popup: hex(&p.popup),
            card: hex(&p.card),
            border: hex(&p.border),
            text: hex(&p.text),
            on_accent: hex(&p.on_accent),
        }
    }

    fn surface(&self, surface: Surface) -> Color {
        match surface {
            Surface::Window => self.window,
            Surface::Tree => self.tree,
            Surface::Lists => self.lists,
            Surface::Plan => self.plan,
            Surface::Detail => self.detail,
            Surface::Popup => self.popup,
        }
    }
}

/// The styles every part of the screen draws with.
pub struct Palette {
    accent: Option<Color>,
    muted: Option<Color>,
    danger: Color,
    must: Color,
    nice: Color,
    offline: Color,
    focus: Option<Color>,
    selection: Option<Color>,
    chip: Option<Color>,
    /// `None`: the terminal's own colours.
    shades: Option<Shades>,
    theme: Theme,
}

impl Palette {
    /// What `app` draws with.
    pub fn new(app: &App) -> Palette {
        let vm = &app.vm.theme;
        // An empty palette: the core hasn't answered yet.
        if app.truecolor && !app.config.theme.terminal_colors && !vm.palette.window.is_empty() {
            Palette::themed(&app.config, vm)
        } else {
            Palette::of(&app.config)
        }
    }

    /// The terminal's colours.
    pub fn of(config: &Config) -> Palette {
        let theme = &config.theme;
        Palette {
            accent: color(theme.accent),
            muted: color(theme.muted),
            danger: color(theme.danger).unwrap_or(Color::Red),
            must: color(theme.must).unwrap_or(Color::Red),
            nice: color(theme.nice).unwrap_or(Color::Green),
            offline: Color::Yellow,
            focus: color(theme.focus),
            selection: color(theme.selection),
            chip: color(theme.chip),
            shades: None,
            theme: theme.clone(),
        }
    }

    /// The core's theme.
    fn themed(config: &Config, vm: &ThemeVm) -> Palette {
        let theme = &config.theme;
        let p: &PaletteVm = &vm.palette;
        let role = |config: ConfigColor, own: &str| color(config).unwrap_or_else(|| hex(own));
        let accent = role(theme.accent, &p.accent);
        Palette {
            accent: Some(accent),
            muted: Some(role(theme.muted, &p.muted)),
            danger: role(theme.danger, &p.danger),
            must: role(theme.must, &p.must),
            nice: role(theme.nice, &p.nice),
            offline: accent,
            focus: Some(role(theme.focus, &p.card_selected)),
            selection: Some(role(theme.selection, &p.card_selected)),
            chip: color(theme.chip),
            shades: Some(Shades::of(vm)),
            theme: theme.clone(),
        }
    }

    /// Whether the theme's colours are on: tasks are blocks, panes have
    /// their shades.
    pub fn themed_look(&self) -> bool {
        self.shades.is_some()
    }

    /// Fills `area` with a surface and the text colour on it.
    pub fn fill(&self, buf: &mut Buffer, area: Rect, surface: Surface) {
        if let Some(s) = &self.shades {
            let style = Style::new().fg(s.text).bg(s.surface(surface));
            buf.set_style(area, style);
        }
    }

    /// The tree entry the task being placed goes to.
    pub fn target(&self, style: Style) -> Style {
        match (&self.shades, self.accent) {
            (Some(s), Some(accent)) => style.fg(s.on_accent).bg(accent),
            _ => style.add_modifier(Modifier::REVERSED),
        }
        .add_modifier(Modifier::BOLD)
    }

    /// Takes a cell back from the target while a task is being placed.
    pub fn dim(&self, cell: &mut Cell) {
        let Some(s) = &self.shades else {
            cell.modifier.remove(Modifier::REVERSED | Modifier::BOLD);
            cell.modifier.insert(Modifier::DIM);
            return;
        };
        cell.bg = blend(cell.bg, s.window, 0.35);
        cell.fg = blend(cell.fg, cell.bg, 0.45);
        cell.modifier.remove(Modifier::BOLD);
    }

    /// Dim text (inline code) as the theme's secondary text: a terminal's
    /// own dimming would take it under the contrast the themes keep.
    pub fn undim(&self, buf: &mut Buffer) {
        let (Some(s), Some(muted)) = (&self.shades, self.muted) else {
            return;
        };
        for cell in &mut buf.content {
            if cell.modifier.contains(Modifier::DIM) {
                cell.modifier.remove(Modifier::DIM);
                if cell.fg == s.text {
                    cell.fg = muted;
                }
            }
        }
    }

    /// The border around a dialog or a view.
    pub fn border(&self) -> Style {
        match &self.shades {
            Some(s) => Style::new().fg(s.border),
            None => Style::new(),
        }
    }

    /// Dividers and the rules after headers.
    pub fn rule(&self) -> Style {
        match &self.shades {
            Some(s) => Style::new().fg(s.border),
            None => self.muted(),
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
            Some(c) => on(style, c),
            None => style.add_modifier(Modifier::REVERSED),
        }
    }

    /// `style` as a selected row's.
    pub fn selected(&self, style: Style) -> Style {
        match self.selection {
            Some(c) => on(style, c),
            None => style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        }
    }

    /// `style` on a task's block.
    pub fn card(&self, style: Style) -> Style {
        match &self.shades {
            Some(s) => on(style, s.card),
            None => style,
        }
    }

    /// The edges of the focused row: the accent, over the nature's colour
    /// where the row has one.
    pub fn ring(&self, nature: Option<Color>) -> Style {
        let style = Style::new().fg(self.accent.unwrap_or_default());
        match nature {
            Some(c) => style.bg(c),
            None => style,
        }
    }

    /// A colour the core sent (a preset key or `#rrggbb`).
    pub fn preset(&self, name: Option<&str>) -> Option<Color> {
        let name = name?;
        let own = self.theme.resolve(name);
        match &self.shades {
            // Unless `[theme.colors]` changed it.
            Some(s) if own == Presets::default().get(name) => preset(name, s.dark),
            _ => own.and_then(color),
        }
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
            SyncState::Error => self.danger(),
            SyncState::Offline => Style::new().fg(self.offline),
            // Signed out is a choice, not a failure.
            SyncState::Idle | SyncState::Syncing | SyncState::SignedOut => self.muted(),
        }
    }
}

/// `from` moved by `part` of the way to `to`.
fn blend(from: Color, to: Color, part: f32) -> Color {
    let (Color::Rgb(r, g, b), Color::Rgb(tr, tg, tb)) = (from, to) else {
        return from;
    };
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * part).round() as u8;
    Color::Rgb(mix(r, tr), mix(g, tg), mix(b, tb))
}

/// `style` on background `c`, unless it brings its own.
fn on(style: Style, c: Color) -> Style {
    if style.bg.is_some() {
        style
    } else {
        style.bg(c)
    }
}
