//! What the terminal can show, and whether its background is dark: the
//! `System` theme's side in a terminal.

/// The terminal shows any colour, not only its own 16. Windows Terminal
/// doesn't set `COLORTERM`, but always does.
pub fn truecolor() -> bool {
    let colorterm = std::env::var("COLORTERM").unwrap_or_default();
    is_truecolor(&colorterm, std::env::var_os("WT_SESSION").is_some())
}

fn is_truecolor(colorterm: &str, windows_terminal: bool) -> bool {
    windows_terminal || matches!(colorterm, "truecolor" | "24bit")
}

/// Asks the terminal for its background colour. Call it before anything
/// else reads the terminal's input. `true` (dark) when it doesn't say.
pub fn dark_background() -> bool {
    ask().as_deref().and_then(parse_reply).is_none_or(is_dark)
}

/// The query (OSC 11), then one every terminal answers (DA1): its answer
/// says that no other is coming.
#[cfg(unix)]
const QUERY: &[u8] = b"\x1b]11;?\x1b\\\x1b[c";

#[cfg(unix)]
fn ask() -> Option<Vec<u8>> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return None;
    }
    crossterm::terminal::enable_raw_mode().ok()?;
    let reply = read_reply();
    let _ = crossterm::terminal::disable_raw_mode();
    reply
}

#[cfg(unix)]
fn read_reply() -> Option<Vec<u8>> {
    use std::{
        io::Write,
        time::{Duration, Instant},
    };

    use rustix::event::{PollFd, PollFlags, Timespec, poll};

    let mut out = std::io::stdout();
    out.write_all(QUERY).ok()?;
    out.flush().ok()?;
    let input = std::io::stdin();
    let end = Instant::now() + Duration::from_millis(500);
    let mut reply = Vec::new();
    while !answered(&reply) {
        let left = end.checked_duration_since(Instant::now())?;
        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: left.subsec_nanos().into(),
        };
        if poll(&mut [PollFd::new(&input, PollFlags::IN)], Some(&timeout)).ok()? == 0 {
            break;
        }
        // Around std's buffer, which would keep what is left from crossterm.
        let mut chunk = [0; 64];
        match rustix::io::read(&input, &mut chunk).ok()? {
            0 => break,
            n => reply.extend_from_slice(&chunk[..n]),
        }
    }
    Some(reply)
}

#[cfg(not(unix))]
fn ask() -> Option<Vec<u8>> {
    None
}

/// The answer to DA1 is in: `ESC [ ? … c`.
#[cfg(unix)]
fn answered(reply: &[u8]) -> bool {
    reply
        .windows(3)
        .position(|w| w == b"\x1b[?")
        .is_some_and(|start| reply[start..].contains(&b'c'))
}

/// The colour in `ESC ] 11 ; rgb:RRRR/GGGG/BBBB` (one to four hex digits
/// each), from 0 to 1.
fn parse_reply(reply: &[u8]) -> Option<[f32; 3]> {
    let reply = String::from_utf8_lossy(reply);
    let (_, colour) = reply.split_once("]11;rgb:")?;
    let mut parts = colour
        .split(|c: char| c != '/' && !c.is_ascii_hexdigit())
        .next()?
        .split('/');
    let mut channel = || {
        let digits = parts.next().filter(|d| (1..=4).contains(&d.len()))?;
        let most = 16_u32.pow(u32::try_from(digits.len()).ok()?) - 1;
        Some(u32::from_str_radix(digits, 16).ok()? as f32 / most as f32)
    };
    Some([channel()?, channel()?, channel()?])
}

fn is_dark([r, g, b]: [f32; 3]) -> bool {
    0.299 * r + 0.587 * g + 0.114 * b < 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorterm_says_whether_any_colour_shows() {
        assert!(is_truecolor("truecolor", false));
        assert!(is_truecolor("24bit", false));
        assert!(!is_truecolor("", false));
        assert!(!is_truecolor("yes", false));
        assert!(is_truecolor("", true));
    }

    #[test]
    fn the_terminals_answer_gives_its_side() {
        let dark = |reply: &[u8]| parse_reply(reply).map(is_dark);
        assert_eq!(
            dark(b"\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\\x1b[?62c"),
            Some(true)
        );
        assert_eq!(dark(b"\x1b]11;rgb:ff/fb/f0\x07\x1b[?6c"), Some(false));
        assert_eq!(dark(b"\x1b[?62;4c"), None);
        assert_eq!(dark(b"\x1b]11;rgb:zz/00/00\x07"), None);
        assert_eq!(dark(b"\x1b]11;rgb:1e1e/1e1e"), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_second_answer_ends_the_wait() {
        assert!(!answered(b"\x1b]11;rgb:cccc/cccc/cccc\x1b\\"));
        assert!(!answered(b"\x1b]11;rgb:cccc/cccc/cccc\x1b\\\x1b[?6"));
        assert!(answered(b"\x1b]11;rgb:cccc/cccc/cccc\x1b\\\x1b[?62;4c"));
    }
}
