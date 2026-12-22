//! `iwilldo-config`: the desktop config file, read by the TUI and the GUI
//! (PLAN §1 "Shared desktop config", §5 "Keyboard").
//!
//! ```toml
//! # ~/.config/iwilldo/config.toml
//! [keymap]
//! x = "toggle_done"      # bind x as well as space
//! space = "none"         # unbind a default
//! "g i" = "open_trash"   # a key sequence
//!
//! [layout]
//! sources_width = 28     # percent of the window
//! detail_width = 32
//! sources = true         # panes open at start (unset: as you left them)
//! detail = false
//! plan = "week"          # "today", "week", "two_weeks" or "month" (unset: as
//!                        # you left it)
//! split = "stacked"      # or "side_by_side" (unset: as you left it)
//!
//! [theme]
//! accent = "blue"        # a terminal colour name, "#rrggbb" or "default"
//! must = "#d14d41"
//! focus = "#334455"      # the focused row's background (default: reversed)
//! font = "Cascadia Mono" # the GUI's font (unset: Consolas, else the bundled
//!                        # Inconsolata) and its base size in pixels
//! font_size = 15
//! terminal_colors = true # the TUI: the terminal's own 16 colours, not the
//!                        # theme's palette
//!
//! [theme.colors]         # the app's colour presets (projects, members)
//! orange = "#e08030"
//!
//! [defaults]
//! profile = "work"       # unless --profile or IWILLDO_PROFILE says otherwise
//! editor = "nvim"        # for descriptions (else $VISUAL, $EDITOR, vi)
//! server_url = "http://127.0.0.1:10312"   # debug builds only, with issuer
//! issuer = "http://127.0.0.1:9000"
//! ```
//!
//! - `[keymap]` maps keys and key sequences to the core's command set
//!   ([`iwilldo_core::CommandId`], by its serde name) on top of the defaults
//!   ([`CommandId::default_keys`]: the fork's shortcuts plus PLAN §5's new
//!   ones). Keys are `modifier-…-key` (gpui's syntax), sequences are keys
//!   separated by spaces (`"g t"`). `"none"` removes a binding.
//! - `[layout]` and `[theme]` are the shells' appearance; behaviour stays in
//!   the core, so a config can't change what a command does. The panes, plan
//!   mode and split direction a shell starts with are sent to the core as
//!   what a user would do.
//! - `[defaults]`: the profile, the description editor and (debug builds)
//!   the server and issuer.
//! - Anything the file gets wrong is an [`Issue`], and the rest of the file
//!   still applies; both shells show the issues.

mod docs;
mod key;
mod keymap;

use std::{
    fmt,
    path::{Path, PathBuf},
};

use iwilldo_core::{
    CommandId,
    event::{PlanMode, SplitDirection},
};
use serde::Deserialize;

pub use docs::doc;
pub use key::{KeyError, MAX_SEQUENCE, canonical_key, canonical_sequence, display};
pub use keymap::{Binding, HelpEntry, Keymap, Origin, Resolved, Sequencer};

/// The value that removes a binding.
pub const UNBIND: &str = "none";

/// Everything `config.toml` sets.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Config {
    pub keymap: Keymap,
    pub layout: Layout,
    pub theme: Theme,
    pub defaults: Defaults,
}

/// `[layout]`: pane sizes (percentages of the window's width), the panes
/// and plan mode to start with, and when the TUI shows one pane at a time.
/// A size the user dragged (`LayoutVm::sizes`) wins over the width here;
/// which way the lists and days run is set in the app, for every split and
/// plan mode. The week always starts on Monday (PLAN §5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The tree (Inbox, Stash, folders and projects).
    pub sources_width: u16,
    /// The detail pane (`v`).
    pub detail_width: u16,
    /// Open (or close) the sources pane at start; `None`: as last left.
    pub sources: Option<bool>,
    /// Open (or close) the detail pane at start; `None`: as last left.
    pub detail: Option<bool>,
    /// The plan's mode at start; `None`: as last left.
    pub plan: Option<PlanMode>,
    /// The split's direction at start; `None`: as last left.
    pub split: Option<SplitDirection>,
    /// Terminals narrower than this many columns show one pane at a time.
    pub narrow_below: u16,
}

impl Layout {
    /// The range a width may take.
    pub const WIDTHS: std::ops::RangeInclusive<i64> = 10..=60;
    /// The range `narrow_below` may take.
    pub const NARROW: std::ops::RangeInclusive<i64> = 0..=1000;
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            sources_width: 16,
            detail_width: 30,
            sources: None,
            detail: None,
            plan: None,
            split: None,
            narrow_below: 100,
        }
    }
}

/// `[defaults]`: what a process starts with.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Defaults {
    /// The desktop profile when neither `--profile` nor `IWILLDO_PROFILE`
    /// names one.
    pub profile: Option<String>,
    /// The editor for descriptions (a command line; the file is appended).
    /// Else `$VISUAL`, `$EDITOR`, `vi`.
    pub editor: Option<String>,
    /// Debug builds: the server and OIDC issuer to use (both or neither).
    pub server: Option<ServerOverride>,
}

/// A server and its OIDC issuer (debug builds; PLAN §4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerOverride {
    pub url: String,
    pub issuer: String,
}

/// A colour: the terminal's (or the GUI theme's) default, one of the 16
/// terminal colours by name, or `#rrggbb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Color {
    #[default]
    Default,
    Named(NamedColor),
    Rgb(u8, u8, u8),
}

/// The 16 terminal colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamedColor {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    BrightBlack,
    BrightRed,
    BrightGreen,
    BrightYellow,
    BrightBlue,
    BrightMagenta,
    BrightCyan,
    BrightWhite,
}

impl NamedColor {
    pub const ALL: [(&'static str, NamedColor); 16] = [
        ("black", NamedColor::Black),
        ("red", NamedColor::Red),
        ("green", NamedColor::Green),
        ("yellow", NamedColor::Yellow),
        ("blue", NamedColor::Blue),
        ("magenta", NamedColor::Magenta),
        ("cyan", NamedColor::Cyan),
        ("white", NamedColor::White),
        ("bright_black", NamedColor::BrightBlack),
        ("bright_red", NamedColor::BrightRed),
        ("bright_green", NamedColor::BrightGreen),
        ("bright_yellow", NamedColor::BrightYellow),
        ("bright_blue", NamedColor::BrightBlue),
        ("bright_magenta", NamedColor::BrightMagenta),
        ("bright_cyan", NamedColor::BrightCyan),
        ("bright_white", NamedColor::BrightWhite),
    ];
}

impl Color {
    /// `"default"`, a colour name (`"bright_blue"`, also `"bright-blue"` and
    /// `"grey"`/`"gray"` for bright black) or `#rrggbb`.
    pub fn parse(raw: &str) -> Option<Color> {
        let lower = raw.trim().to_ascii_lowercase().replace('-', "_");
        if lower == "default" {
            return Some(Color::Default);
        }
        if let Some(hex) = lower.strip_prefix('#') {
            if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
            return Some(Color::Rgb(byte(0)?, byte(2)?, byte(4)?));
        }
        let lower = match lower.as_str() {
            "grey" | "gray" => "bright_black",
            other => other,
        };
        NamedColor::ALL
            .iter()
            .find(|(name, _)| *name == lower)
            .map(|(_, c)| Color::Named(*c))
    }
}

/// `[theme]`: colours for the shells' chrome. A role set here wins over the
/// colour theme's (`ThemeVm::palette`), and one left out keeps it. Which
/// theme a device uses, and light or dark, are in-app settings (the core's),
/// not config values.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Theme {
    /// Headings, today, links.
    pub accent: Color,
    /// Secondary text: subtitles, counts, done rows.
    pub muted: Color,
    /// Errors, overdue and config problems.
    pub danger: Color,
    /// The "must" nature marker (the fork's red).
    pub must: Color,
    /// The "nice" nature marker (the fork's green).
    pub nice: Color,
    /// The focused row's background (default: reversed video).
    pub focus: Color,
    /// Selected rows' background (default: bold and underlined).
    pub selection: Color,
    /// Chips that have no colour of their own (default: muted).
    pub chip: Color,
    /// The GUI's font family (unset: Consolas where the system has it, else
    /// the bundled Inconsolata).
    pub font: Option<String>,
    /// The GUI's base text size in pixels, 8 to 32 (unset: 14).
    pub font_size: Option<u16>,
    /// The TUI keeps the terminal's own 16 colours, on a terminal that could
    /// show the theme's palette too.
    pub terminal_colors: bool,
    /// `[theme.colors]`: what the app's colour presets (project and member
    /// colours) look like.
    pub colors: Presets,
}

impl Theme {
    const ROLES: [&'static str; 8] = [
        "accent",
        "muted",
        "danger",
        "must",
        "nice",
        "focus",
        "selection",
        "chip",
    ];

    fn role_mut(&mut self, role: &str) -> Option<&mut Color> {
        match role {
            "accent" => Some(&mut self.accent),
            "muted" => Some(&mut self.muted),
            "danger" => Some(&mut self.danger),
            "must" => Some(&mut self.must),
            "nice" => Some(&mut self.nice),
            "focus" => Some(&mut self.focus),
            "selection" => Some(&mut self.selection),
            "chip" => Some(&mut self.chip),
            _ => None,
        }
    }

    /// A colour the core sent (a preset key or `#rrggbb`) as this theme
    /// shows it; `None` for one it doesn't know.
    pub fn resolve(&self, color: &str) -> Option<Color> {
        if color.starts_with('#') {
            return Color::parse(color);
        }
        self.colors.get(color)
    }
}

/// The app's colour presets (the core's project and member colours), in
/// its order.
pub const PRESETS: [&str; 8] = [
    "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink",
];

/// `[theme.colors]`: each preset's colour. By default the terminal's own
/// palette: red, bright red (for orange), yellow, green, cyan (teal), blue,
/// magenta (purple), bright magenta (pink).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Presets {
    colors: [Color; 8],
}

impl Default for Presets {
    fn default() -> Self {
        use NamedColor::*;
        Presets {
            colors: [
                Red,
                BrightRed,
                Yellow,
                Green,
                Cyan,
                Blue,
                Magenta,
                BrightMagenta,
            ]
            .map(Color::Named),
        }
    }
}

impl Presets {
    /// The colour of preset `name`.
    pub fn get(&self, name: &str) -> Option<Color> {
        let i = PRESETS.iter().position(|p| *p == name)?;
        Some(self.colors[i])
    }

    fn slot(&mut self, name: &str) -> Option<&mut Color> {
        let i = PRESETS.iter().position(|p| *p == name)?;
        Some(&mut self.colors[i])
    }
}

/// Something in the config file that was not applied, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    /// The file isn't valid TOML (nothing in it was applied).
    Syntax(String),
    /// The file exists but couldn't be read.
    Unreadable(String),
    /// A top-level key or table this version doesn't know.
    UnknownSetting(String),
    /// A table (`[keymap]`, `[layout]`, `[theme]`, `[theme.colors]`,
    /// `[defaults]`) that isn't a table.
    NotATable(String),
    /// A key string that isn't `modifier-…-key` (or a sequence of them).
    BadKey { key: String, reason: KeyError },
    /// A binding whose value isn't a command name (or `"none"`).
    UnknownCommand { key: String, command: String },
    /// A binding whose value isn't a string.
    NotAString { key: String },
    /// Two spellings of one key (`"ctrl-j"` and `"Ctrl-J"`); the later one won.
    Duplicate { key: String },
    /// `key` is bound and starts the longer sequences in `dropped`, which
    /// could never be typed: they were removed (the shorter binding wins).
    Shadowed { key: String, dropped: Vec<String> },
    /// A `[layout]` or `[theme]` value out of range or of the wrong type.
    BadValue {
        setting: String,
        value: String,
        expected: String,
    },
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Issue::Syntax(e) => write!(f, "config is not valid TOML, using defaults: {e}"),
            Issue::Unreadable(e) => write!(f, "config can't be read, using defaults: {e}"),
            Issue::UnknownSetting(k) => write!(f, "unknown setting {k:?} (ignored)"),
            Issue::NotATable(k) => write!(f, "[{k}] must be a table (ignored)"),
            Issue::BadKey { key, reason } => write!(f, "keymap: bad key {key:?}: {reason}"),
            Issue::UnknownCommand { key, command } => write!(
                f,
                "keymap: {key:?} = {command:?} is not a command (see `iwilldo keys`; or {UNBIND:?} to unbind)",
            ),
            Issue::NotAString { key } => {
                write!(f, "keymap: {key:?} must be a command name in quotes")
            }
            Issue::Duplicate { key } => write!(f, "keymap: {key:?} is bound twice; the last wins"),
            Issue::Shadowed { key, dropped } => write!(
                f,
                "keymap: {key:?} is bound, so {} can't be typed (removed; unbind {key:?} to use them)",
                dropped
                    .iter()
                    .map(|d| format!("{d:?}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Issue::BadValue {
                setting,
                value,
                expected,
            } => write!(f, "{setting} = {value}: expected {expected} (ignored)"),
        }
    }
}

/// A config plus whatever in the file couldn't be applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub config: Config,
    pub issues: Vec<Issue>,
}

impl Loaded {
    /// The issues as lines to show, prefixed with the file's path.
    pub fn notices(&self, path: &Path) -> Vec<String> {
        self.issues
            .iter()
            .map(|i| format!("{}: {i}", path.display()))
            .collect()
    }
}

/// `$XDG_CONFIG_HOME/iwilldo/config.toml`, else
/// `~/.config/iwilldo/config.toml`; on Windows, instead of the latter,
/// `%APPDATA%\iwilldo\config.toml`.
pub fn default_path() -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let base = xdg.or_else(user_config_dir)?;
    Some(base.join("iwilldo").join("config.toml"))
}

#[cfg(not(windows))]
fn user_config_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|h| h.join(".config"))
}

#[cfg(windows)]
fn user_config_dir() -> Option<PathBuf> {
    let dir = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    dir("APPDATA").or_else(|| Some(dir("USERPROFILE")?.join("AppData").join("Roaming")))
}

/// Loads `path` (or the default path), returning the config and the notices
/// to show. What both shells do at start.
pub fn load_or_default(path: Option<&Path>) -> (Config, Vec<String>) {
    match path.map(Path::to_path_buf).or_else(default_path) {
        Some(path) => {
            let loaded = load(&path);
            let notices = loaded.notices(&path);
            (loaded.config, notices)
        }
        None => (Config::default(), Vec::new()),
    }
}

/// Loads the config at `path`. A missing file is the defaults, with no
/// issues.
pub fn load(path: &Path) -> Loaded {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded {
            config: Config::default(),
            issues: Vec::new(),
        },
        Err(e) => Loaded {
            config: Config::default(),
            issues: vec![Issue::Unreadable(format!("{}: {e}", path.display()))],
        },
    }
}

/// Parses config text over the defaults.
pub fn parse(text: &str) -> Loaded {
    let mut config = Config::default();
    let mut issues = Vec::new();
    let table: toml::Table = match text.parse() {
        Ok(table) => table,
        Err(e) => {
            issues.push(Issue::Syntax(e.to_string()));
            return Loaded { config, issues };
        }
    };
    for (name, value) in table {
        let toml::Value::Table(section) = value else {
            if matches!(name.as_str(), "keymap" | "layout" | "theme" | "defaults") {
                issues.push(Issue::NotATable(name));
            } else {
                issues.push(Issue::UnknownSetting(name));
            }
            continue;
        };
        match name.as_str() {
            "keymap" => config.keymap.apply(section, &mut issues),
            "layout" => apply_layout(&mut config.layout, section, &mut issues),
            "theme" => apply_theme(&mut config.theme, section, &mut issues),
            "defaults" => apply_defaults(&mut config.defaults, section, &mut issues),
            _ => issues.push(Issue::UnknownSetting(name)),
        }
    }
    Loaded { config, issues }
}

fn apply_layout(layout: &mut Layout, table: toml::Table, issues: &mut Vec<Issue>) {
    for (name, value) in table {
        let setting = format!("layout.{name}");
        match name.as_str() {
            "sources_width" | "detail_width" => {
                let slot = if name == "sources_width" {
                    &mut layout.sources_width
                } else {
                    &mut layout.detail_width
                };
                match value {
                    toml::Value::Integer(n) if Layout::WIDTHS.contains(&n) => {
                        *slot = u16::try_from(n).unwrap_or(*slot);
                    }
                    other => issues.push(bad_value(
                        setting,
                        &other,
                        format!(
                            "a percentage from {} to {}",
                            Layout::WIDTHS.start(),
                            Layout::WIDTHS.end()
                        ),
                    )),
                }
            }
            "sources" | "detail" => {
                let slot = if name == "sources" {
                    &mut layout.sources
                } else {
                    &mut layout.detail
                };
                match value {
                    toml::Value::Boolean(open) => *slot = Some(open),
                    other => issues.push(bad_value(setting, &other, "true or false".into())),
                }
            }
            "plan" => match value.as_str() {
                Some("two_weeks") => layout.plan = Some(PlanMode::TwoWeeks),
                Some("today") => layout.plan = Some(PlanMode::Today),
                Some("week") => layout.plan = Some(PlanMode::Week),
                Some("month") => layout.plan = Some(PlanMode::Month),
                _ => issues.push(bad_value(
                    setting,
                    &value,
                    "\"today\", \"week\", \"two_weeks\" or \"month\"".into(),
                )),
            },
            "split" => match value.as_str() {
                Some("side_by_side") => layout.split = Some(SplitDirection::SideBySide),
                Some("stacked") => layout.split = Some(SplitDirection::Stacked),
                _ => issues.push(bad_value(
                    setting,
                    &value,
                    "\"side_by_side\" or \"stacked\"".into(),
                )),
            },
            "narrow_below" => match value {
                toml::Value::Integer(n) if Layout::NARROW.contains(&n) => {
                    layout.narrow_below = u16::try_from(n).unwrap_or(layout.narrow_below);
                }
                other => issues.push(bad_value(
                    setting,
                    &other,
                    format!(
                        "a number of columns from {} to {}",
                        Layout::NARROW.start(),
                        Layout::NARROW.end()
                    ),
                )),
            },
            _ => issues.push(Issue::UnknownSetting(setting)),
        }
    }
}

fn bad_value(setting: String, value: &toml::Value, expected: String) -> Issue {
    Issue::BadValue {
        setting,
        value: value.to_string(),
        expected,
    }
}

fn color_expected() -> String {
    format!(
        "\"default\", \"#rrggbb\" or a colour name ({})",
        NamedColor::ALL
            .iter()
            .map(|(n, _)| *n)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// The base text sizes the GUI's rows can hold.
const FONT_SIZES: std::ops::RangeInclusive<u16> = 8..=32;

fn apply_theme(theme: &mut Theme, table: toml::Table, issues: &mut Vec<Issue>) {
    for (name, value) in table {
        if name == "colors" {
            match value {
                toml::Value::Table(colors) => apply_presets(&mut theme.colors, colors, issues),
                _ => issues.push(Issue::NotATable("theme.colors".into())),
            }
            continue;
        }
        if name == "font" {
            match value.as_str().map(str::trim).filter(|f| !f.is_empty()) {
                Some(font) => theme.font = Some(font.to_owned()),
                None => issues.push(bad_value("theme.font".into(), &value, "a font name".into())),
            }
            continue;
        }
        if name == "font_size" {
            match value.as_integer().map(u16::try_from) {
                Some(Ok(size)) if FONT_SIZES.contains(&size) => theme.font_size = Some(size),
                _ => issues.push(bad_value(
                    "theme.font_size".into(),
                    &value,
                    "a size in pixels, 8 to 32".into(),
                )),
            }
            continue;
        }
        if name == "terminal_colors" {
            match value.as_bool() {
                Some(on) => theme.terminal_colors = on,
                None => issues.push(bad_value(
                    "theme.terminal_colors".into(),
                    &value,
                    "true or false".into(),
                )),
            }
            continue;
        }
        let Some(slot) = theme.role_mut(&name) else {
            issues.push(Issue::UnknownSetting(format!("theme.{name}")));
            continue;
        };
        match value.as_str().and_then(Color::parse) {
            Some(color) => *slot = color,
            None => issues.push(bad_value(format!("theme.{name}"), &value, color_expected())),
        }
    }
}

fn apply_presets(presets: &mut Presets, table: toml::Table, issues: &mut Vec<Issue>) {
    for (name, value) in table {
        let setting = format!("theme.colors.{name}");
        let Some(slot) = presets.slot(&name) else {
            issues.push(Issue::UnknownSetting(setting));
            continue;
        };
        match value.as_str().and_then(Color::parse) {
            Some(color) => *slot = color,
            None => issues.push(bad_value(setting, &value, color_expected())),
        }
    }
}

fn apply_defaults(defaults: &mut Defaults, table: toml::Table, issues: &mut Vec<Issue>) {
    let mut url = None;
    let mut issuer = None;
    for (name, value) in table {
        let setting = format!("defaults.{name}");
        let text = value.as_str().map(str::trim).filter(|t| !t.is_empty());
        match name.as_str() {
            "profile" => match text {
                Some(p) if profile_name_ok(p) => defaults.profile = Some(p.to_owned()),
                _ => issues.push(bad_value(
                    setting,
                    &value,
                    "a profile name (letters, digits, '-', '_', '.')".into(),
                )),
            },
            "editor" => match text {
                Some(e) => defaults.editor = Some(e.to_owned()),
                None => issues.push(bad_value(setting, &value, "a command".into())),
            },
            "server_url" | "issuer" => match text {
                Some(u) if u.starts_with("http://") || u.starts_with("https://") => {
                    if name == "server_url" {
                        url = Some(u.to_owned());
                    } else {
                        issuer = Some(u.to_owned());
                    }
                }
                _ => issues.push(bad_value(setting, &value, "an http(s) URL".into())),
            },
            _ => issues.push(Issue::UnknownSetting(setting)),
        }
    }
    match (url, issuer) {
        (Some(url), Some(issuer)) => defaults.server = Some(ServerOverride { url, issuer }),
        (None, None) => {}
        (url, issuer) => issues.push(Issue::BadValue {
            setting: if url.is_some() {
                "defaults.server_url".into()
            } else {
                "defaults.issuer".into()
            },
            value: url.or(issuer).unwrap_or_default(),
            expected: "both defaults.server_url and defaults.issuer".into(),
        }),
    }
}

/// A name `iwilldo-runtime` accepts as a profile.
fn profile_name_ok(name: &str) -> bool {
    !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A command by its serde name (`"toggle_done"`).
pub fn parse_command(name: &str) -> Option<CommandId> {
    CommandId::deserialize(toml::Value::String(name.to_owned())).ok()
}

/// A command's serde name (what `[keymap]` values use).
pub fn command_name(command: CommandId) -> &'static str {
    // Every variant serializes as a string, so this always matches.
    COMMAND_NAMES
        .iter()
        .find(|(c, _)| *c == command)
        .map_or("", |(_, n)| n)
}

/// Every command's serde name, in help order.
pub fn command_names() -> Vec<&'static str> {
    COMMAND_NAMES.iter().map(|(_, n)| *n).collect()
}

/// The theme roles `[theme]` accepts.
pub fn theme_roles() -> &'static [&'static str] {
    &Theme::ROLES
}

static COMMAND_NAMES: std::sync::LazyLock<Vec<(CommandId, &'static str)>> =
    std::sync::LazyLock::new(|| {
        CommandId::ALL
            .iter()
            .map(|c| {
                let name = toml::Value::try_from(c)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default();
                (*c, &*Box::leak(name.into_boxed_str()))
            })
            .collect()
    });

#[cfg(test)]
mod tests;
