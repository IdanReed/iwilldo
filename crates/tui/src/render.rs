//! Rendering a view model off-screen (`iwilldo dev render`): the same
//! [`ui::draw`] the TUI runs, into a `TestBackend`, written out as plain
//! text, ANSI-coloured text, or an SVG of the terminal under a light or
//! dark palette, with the core's theme unless `[theme] terminal_colors` is
//! set. The T5 screenshot step (`nix/tui.nix`) turns the SVGs into
//! PNGs for every fixture in `fixtures/viewmodels/`.

use std::fmt::Write as _;

use iwilldo_config::Config;
use iwilldo_core::{ViewModel, event::ThemeChoice, palette};
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::Buffer,
    style::{Color, Modifier},
};
use unicode_width::UnicodeWidthStr;

use crate::{app::App, ui};

/// The output formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Ansi,
    Svg,
}

/// A terminal colour scheme for the SVG.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Dark,
    Light,
}

/// `vm` drawn by the TUI at `width` × `height` with `config`.
///
/// # Panics
/// Never: the test backend can't fail.
pub fn buffer(vm: ViewModel, config: Config, width: u16, height: u16) -> Buffer {
    drawn(App::new(config, Vec::new()), vm, None, width, height)
}

/// [`buffer`] on a truecolor terminal: with the view model's theme, or for
/// a view model that follows the system, `scheme`'s.
pub fn themed_buffer(
    vm: ViewModel,
    config: Config,
    scheme: Scheme,
    width: u16,
    height: u16,
) -> Buffer {
    typed_buffer(vm, None, config, scheme, width, height)
}

/// [`themed_buffer`] with `typed` in the open text field: what is being
/// typed is the shell's, so a view model doesn't have it.
pub fn typed_buffer(
    mut vm: ViewModel,
    typed: Option<&str>,
    config: Config,
    scheme: Scheme,
    width: u16,
    height: u16,
) -> Buffer {
    if vm.theme.choice == ThemeChoice::System {
        let dark = scheme == Scheme::Dark;
        let name = palette::default_name(dark);
        vm.theme.dark = dark;
        vm.theme.name = name;
        vm.theme.palette = palette::palette(name);
    }
    let mut app = App::new(config, Vec::new());
    app.truecolor = true;
    drawn(app, vm, typed, width, height)
}

fn drawn(mut app: App, vm: ViewModel, typed: Option<&str>, width: u16, height: u16) -> Buffer {
    let _ = app.set_view(vm);
    if let (Some(input), Some(typed)) = (&mut app.input, typed) {
        input.editor.set(typed);
    }
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test backend");
    terminal
        .draw(|f| ui::draw(f, &app))
        .expect("drawing to memory");
    let mut buffer = terminal.backend().buffer().clone();
    // A wide glyph covers the cell after it, which ratatui leaves unstyled
    // (a terminal never sees that cell).
    let columns = usize::from(width.max(1));
    for row in buffer.content.chunks_mut(columns) {
        for x in 1..row.len() {
            if UnicodeWidthStr::width(row[x - 1].symbol()) > 1 {
                row[x].fg = row[x - 1].fg;
                row[x].bg = row[x - 1].bg;
                row[x].modifier = row[x - 1].modifier & Modifier::REVERSED;
            }
        }
    }
    buffer
}

/// The buffer as text in `format`.
pub fn write(buffer: &Buffer, format: Format, scheme: Scheme) -> String {
    match format {
        Format::Text => text(buffer),
        Format::Ansi => ansi(buffer),
        Format::Svg => svg(buffer, scheme),
    }
}

/// The buffer's characters, one line per row.
pub fn text(buffer: &Buffer) -> String {
    let area = buffer.area;
    let mut out = String::new();
    for y in 0..area.height {
        for x in 0..area.width {
            out.push_str(buffer[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn sgr_color(c: Color, fg: bool) -> Option<String> {
    let base = if fg { 30 } else { 40 };
    Some(match c {
        Color::Reset => return None,
        Color::Black => format!("{base}"),
        Color::Red => format!("{}", base + 1),
        Color::Green => format!("{}", base + 2),
        Color::Yellow => format!("{}", base + 3),
        Color::Blue => format!("{}", base + 4),
        Color::Magenta => format!("{}", base + 5),
        Color::Cyan => format!("{}", base + 6),
        Color::Gray => format!("{}", base + 7),
        Color::DarkGray => format!("{}", base + 60),
        Color::LightRed => format!("{}", base + 61),
        Color::LightGreen => format!("{}", base + 62),
        Color::LightYellow => format!("{}", base + 63),
        Color::LightBlue => format!("{}", base + 64),
        Color::LightMagenta => format!("{}", base + 65),
        Color::LightCyan => format!("{}", base + 66),
        Color::White => format!("{}", base + 67),
        Color::Rgb(r, g, b) => format!("{};2;{r};{g};{b}", base + 8),
        Color::Indexed(i) => format!("{};5;{i}", base + 8),
    })
}

/// The buffer with ANSI SGR colours, for `cat` in a terminal.
pub fn ansi(buffer: &Buffer) -> String {
    let area = buffer.area;
    let mut out = String::new();
    for y in 0..area.height {
        let mut last = String::new();
        for x in 0..area.width {
            let cell = &buffer[(x, y)];
            let mut codes = vec!["0".to_owned()];
            let m = cell.modifier;
            for (flag, code) in [
                (Modifier::BOLD, "1"),
                (Modifier::DIM, "2"),
                (Modifier::ITALIC, "3"),
                (Modifier::UNDERLINED, "4"),
                (Modifier::REVERSED, "7"),
                (Modifier::CROSSED_OUT, "9"),
            ] {
                if m.contains(flag) {
                    codes.push(code.to_owned());
                }
            }
            codes.extend(sgr_color(cell.fg, true));
            codes.extend(sgr_color(cell.bg, false));
            let sgr = format!("\x1b[{}m", codes.join(";"));
            if sgr != last {
                out.push_str(&sgr);
                last = sgr;
            }
            out.push_str(cell.symbol());
        }
        out.push_str("\x1b[0m\n");
    }
    out
}

/// A terminal palette: background, foreground, then the 16 ANSI colours.
struct Palette {
    bg: &'static str,
    fg: &'static str,
    ansi: [&'static str; 16],
}

const DARK: Palette = Palette {
    bg: "#1e1e1e",
    fg: "#d4d4d4",
    ansi: [
        "#000000", "#cd3131", "#0dbc79", "#e5e510", "#2472c8", "#bc3fbc", "#11a8cd", "#e5e5e5",
        "#666666", "#f14c4c", "#23d18b", "#f5f543", "#3b8eea", "#d670d6", "#29b8db", "#ffffff",
    ],
};

const LIGHT: Palette = Palette {
    bg: "#ffffff",
    fg: "#333333",
    ansi: [
        "#000000", "#cd3131", "#00bc00", "#949800", "#0451a5", "#bc05bc", "#0598bc", "#555555",
        "#666666", "#cd3131", "#14ce14", "#b5ba00", "#0451a5", "#bc05bc", "#0598bc", "#a5a5a5",
    ],
};

fn hex(p: &Palette, c: Color, default: &'static str) -> String {
    let i = match c {
        Color::Reset => return default.to_owned(),
        Color::Black => 0,
        Color::Red => 1,
        Color::Green => 2,
        Color::Yellow => 3,
        Color::Blue => 4,
        Color::Magenta => 5,
        Color::Cyan => 6,
        Color::Gray => 7,
        Color::DarkGray => 8,
        Color::LightRed => 9,
        Color::LightGreen => 10,
        Color::LightYellow => 11,
        Color::LightBlue => 12,
        Color::LightMagenta => 13,
        Color::LightCyan => 14,
        Color::White => 15,
        Color::Rgb(r, g, b) => return format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Indexed(i) if i < 16 => usize::from(i),
        Color::Indexed(_) => return default.to_owned(),
    };
    p.ansi[i].to_owned()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The arms (up, down, left, right) of a box-drawing character.
fn box_arms(symbol: &str) -> Option<[bool; 4]> {
    Some(match symbol {
        "│" | "┃" => [true, true, false, false],
        "─" | "━" => [false, false, true, true],
        "┌" | "┏" => [false, true, false, true],
        "┐" | "┓" => [false, true, true, false],
        "└" | "┗" => [true, false, false, true],
        "┘" | "┛" => [true, false, true, false],
        "├" => [true, true, false, true],
        "┤" => [true, true, true, false],
        "┬" => [false, true, true, true],
        "┴" => [true, false, true, true],
        "┼" => [true, true, true, true],
        _ => return None,
    })
}

/// A path from the cell's centre out through each arm.
fn box_path(x0: f32, y0: f32, [up, down, left, right]: [bool; 4]) -> String {
    let (cx, cy) = (x0 + CELL_W / 2.0, y0 + CELL_H / 2.0);
    let mut d = String::new();
    for (on, (x, y)) in [
        (up, (cx, y0)),
        (down, (cx, y0 + CELL_H)),
        (left, (x0, cy)),
        (right, (x0 + CELL_W, cy)),
    ] {
        if on {
            let _ = write!(d, "M{cx:.2} {cy:.2}L{x:.2} {y:.2}");
        }
    }
    d
}

/// Cell size in px for the SVG (DejaVu Sans Mono at 14 px).
const CELL_W: f32 = 8.43;
const CELL_H: f32 = 18.0;
const FONT: &str = "DejaVu Sans Mono, Noto Color Emoji, monospace";

/// The buffer as an SVG terminal: cell backgrounds, then runs of text with
/// their colours and attributes, each run stretched to its cells.
pub fn svg(buffer: &Buffer, scheme: Scheme) -> String {
    let p = match scheme {
        Scheme::Dark => &DARK,
        Scheme::Light => &LIGHT,
    };
    let area = buffer.area;
    let (w, h) = (
        f32::from(area.width) * CELL_W + 16.0,
        f32::from(area.height) * CELL_H + 16.0,
    );
    // The margin takes the theme's background.
    let margin = match buffer.cell((0, 0)).map(|c| c.bg) {
        Some(c @ Color::Rgb(..)) => hex(p, c, p.bg),
        _ => p.bg.to_owned(),
    };
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.1} {h:.1}"><rect width="100%" height="100%" fill="{}"/><g transform="translate(8 8)" font-family="{FONT}" font-size="14px">"#,
        margin
    );
    for y in 0..area.height {
        // A run: cells with the same style, drawn as one text element.
        let mut x = 0;
        while x < area.width {
            let cell = &buffer[(x, y)];
            let style = (cell.fg, cell.bg, cell.modifier);
            // A wide glyph is its own run over the cells it covers; the blank
            // cell the buffer keeps behind it is never drawn, as in a terminal.
            let wide = cell.symbol().width() > 1;
            let covers = u16::try_from(cell.symbol().width().max(1)).unwrap_or(1);
            let mut end = (x + covers).min(area.width);
            while !wide && end < area.width {
                let next = &buffer[(end, y)];
                if (next.fg, next.bg, next.modifier) != style || next.symbol().width() > 1 {
                    break;
                }
                end += 1;
            }
            let reversed = cell.modifier.contains(Modifier::REVERSED);
            let (mut fg, mut bg) = (hex(p, cell.fg, p.fg), hex(p, cell.bg, p.bg));
            if reversed {
                std::mem::swap(&mut fg, &mut bg);
            }
            let (x0, y0) = (f32::from(x) * CELL_W, f32::from(y) * CELL_H);
            let width = f32::from(end - x) * CELL_W;
            if bg != margin {
                let _ = write!(
                    out,
                    r#"<rect x="{x0:.2}" y="{y0:.2}" width="{width:.2}" height="{CELL_H}" fill="{bg}"/>"#
                );
            }
            // Box-drawing cells are drawn as strokes through the cell (a
            // font's glyphs leave gaps between rows); the rest as text.
            let mut run = String::new();
            for i in x..if wide { x + 1 } else { end } {
                let symbol = buffer[(i, y)].symbol();
                match box_arms(symbol) {
                    Some(arms) => {
                        let opacity = if cell.modifier.contains(Modifier::DIM) {
                            r#" stroke-opacity="0.55""#
                        } else {
                            ""
                        };
                        let heavy = if matches!(symbol, "┃" | "━" | "┏" | "┓" | "┗" | "┛")
                        {
                            3
                        } else {
                            1
                        };
                        let _ = write!(
                            out,
                            r#"<path d="{}" stroke="{fg}" stroke-width="{heavy}"{opacity}/>"#,
                            box_path(f32::from(i) * CELL_W, y0, arms)
                        );
                        run.push(' ');
                    }
                    None => run.push_str(symbol),
                }
            }
            if !run.trim().is_empty() {
                let m = cell.modifier;
                let mut attrs = String::new();
                if m.contains(Modifier::BOLD) {
                    attrs.push_str(r#" font-weight="bold""#);
                }
                if m.contains(Modifier::ITALIC) {
                    attrs.push_str(r#" font-style="italic""#);
                }
                if m.contains(Modifier::DIM) {
                    attrs.push_str(r#" fill-opacity="0.55""#);
                }
                let mut deco = Vec::new();
                if m.contains(Modifier::UNDERLINED) {
                    deco.push("underline");
                }
                if m.contains(Modifier::CROSSED_OUT) {
                    deco.push("line-through");
                }
                if !deco.is_empty() {
                    let _ = write!(attrs, r#" text-decoration="{}""#, deco.join(" "));
                }
                let _ = write!(
                    out,
                    r#"<text x="{x0:.2}" y="{:.2}" fill="{fg}" textLength="{width:.2}" lengthAdjust="spacingAndGlyphs" xml:space="preserve"{attrs}>{}</text>"#,
                    y0 + CELL_H * 0.75,
                    escape(&run)
                );
            }
            x = end;
        }
    }
    out.push_str("</g></svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    #[test]
    fn every_format_draws_the_same_screen() {
        let buffer = buffer(sample::ready(), Config::default(), 160, 20);
        let plain = text(&buffer);
        assert!(plain.contains("Call the plumber"), "{plain}");
        assert_eq!(plain.lines().count(), 20);
        let coloured = ansi(&buffer);
        assert!(coloured.contains("\x1b["));
        assert!(coloured.contains("Call the plumber"));
        for scheme in [Scheme::Dark, Scheme::Light] {
            let image = svg(&buffer, scheme);
            assert!(image.starts_with("<svg"));
            assert!(image.contains("Call the plumber"));
            assert!(image.trim_end().ends_with("</svg>"));
        }
        assert_ne!(svg(&buffer, Scheme::Dark), svg(&buffer, Scheme::Light));
        assert_eq!(escape("<a & \"b\">"), "&lt;a &amp; &quot;b&quot;&gt;");
    }

    /// What a fixture's user typed shows in the open field.
    #[test]
    fn typed_text_shows_in_the_open_field() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/viewmodels/dialog__capture.json"
        );
        let json = std::fs::read_to_string(path).unwrap();
        let vm: ViewModel = serde_json::from_str(&json).unwrap();
        let config = Config::default();
        let shown = typed_buffer(vm, Some("Buy paint @fri"), config, Scheme::Dark, 120, 40);
        assert!(text(&shown).contains("› Buy paint @fri"));
    }

    /// The title after an emoji starts where the terminal draws it, whether
    /// or not the blank cell behind the glyph has the row's style.
    #[test]
    fn a_wide_glyph_covers_its_two_cells() {
        use ratatui::{layout::Rect, style::Style};
        let mut buffer = Buffer::empty(Rect::new(0, 0, 10, 1));
        buffer.set_string(0, 0, "🏠 Home", Style::new().fg(Color::Red));
        let mut styled = buffer.clone();
        styled.set_style(styled.area, Style::new().fg(Color::Red));
        for buffer in [buffer, styled] {
            let image = svg(&buffer, Scheme::Dark);
            let two = format!(r#"textLength="{:.2}""#, 2.0 * CELL_W);
            let glyph = image.split("<text").find(|t| t.contains("🏠")).unwrap();
            assert!(glyph.contains(&two) && glyph.contains(">🏠<"), "{glyph}");
            let title = image.split("<text").find(|t| t.contains("Home")).unwrap();
            let at = format!(r#" x="{:.2}""#, 2.0 * CELL_W);
            assert!(
                title.starts_with(&at) && title.contains("> Home"),
                "{title}"
            );
        }
    }
}
