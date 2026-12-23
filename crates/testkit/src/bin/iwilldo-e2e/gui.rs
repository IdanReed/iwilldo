//! The real GUI (`iwilldo-desktop`) under the headless compositor the e2e
//! script started (its `WAYLAND_DISPLAY`, `SWAYSOCK`), driven with real
//! Wayland input through wayvnc (`vncdo`): it adds tasks with its button and
//! popup, clicks checkboxes, drags rows onto plan days. Where things are
//! comes from its `--ready-file` (the painted layout, rewritten on change).
//! The other devices' edits move rows at any moment, so a press looks again
//! at what is under the pointer first, as a person does.

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::{pointer::Pointer, tui::isolate};

pub struct Gui {
    child: Child,
    pub replica: PathBuf,
    pub ready: PathBuf,
    vnc_port: u16,
    log: PathBuf,
}

/// The bounds of a layout line (`<kind> <pane> <name…> x y w h`).
fn bounds(line: &str) -> Option<(f32, f32, f32, f32)> {
    let mut nums = line.rsplitn(5, ' ');
    let h = nums.next()?.parse().ok()?;
    let w = nums.next()?.parse().ok()?;
    let y = nums.next()?.parse().ok()?;
    let x = nums.next()?.parse().ok()?;
    Some((x, y, w, h))
}

/// The layout line starting with `prefix `.
fn find<'a>(layout: &'a str, prefix: &str) -> Option<&'a str> {
    layout
        .lines()
        .find(|l| l.strip_prefix(prefix).is_some_and(|l| l.starts_with(' ')))
}

/// Where the list that `line` is a row of shows its rows, if they scroll.
fn shows<'a>(layout: &'a str, line: &str) -> Option<&'a str> {
    let mut shows = None;
    for l in layout.lines() {
        if l.starts_with("list ") {
            shows = None;
        } else if l.starts_with("shows ") {
            shows = Some(l);
        }
        if l == line {
            return shows;
        }
    }
    None
}

impl Gui {
    /// Starts `bin` on `replica` (already enrolled) and waits until it
    /// reports its layout.
    pub fn start(bin: &Path, dir: &Path, replica: &Path, vnc_port: u16) -> Result<Gui, String> {
        let ready = dir.join("gui.ready");
        let log = dir.join("gui.log");
        let mut cmd = Command::new(bin);
        cmd.arg("--replica")
            .arg(replica)
            .arg("--config")
            .arg(dir.join("config.toml"))
            .arg("--ready-file")
            .arg(&ready)
            .stdin(Stdio::null())
            .stdout(std::fs::File::create(&log).map_err(|e| e.to_string())?)
            .stderr(std::fs::File::create(dir.join("gui.err")).map_err(|e| e.to_string())?);
        isolate(&mut cmd, dir);
        let child = cmd
            .spawn()
            .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
        let mut gui = Gui {
            child,
            replica: replica.to_path_buf(),
            ready,
            vnc_port,
            log,
        };
        gui.await_line("button quick-add", Duration::from_secs(60))?;
        // The plan opens on Today; the edits need the days after it too.
        gui.click("button plan-mode:two-weeks")?;
        Ok(gui)
    }

    pub fn layout(&self) -> String {
        std::fs::read_to_string(&self.ready).unwrap_or_default()
    }

    /// Whether the GUI is still running.
    pub fn alive(&mut self) -> Result<(), String> {
        match self.child.try_wait() {
            Ok(None) => Ok(()),
            other => Err(format!(
                "iwilldo-desktop exited ({other:?}); see {}",
                self.log.display()
            )),
        }
    }

    /// Waits until the layout has a line starting with `prefix ` (`input
    /// line`, `row plan Gui garlic`, …).
    pub fn await_line(&mut self, prefix: &str, limit: Duration) -> Result<String, String> {
        let deadline = Instant::now() + limit;
        loop {
            if let Some(line) = find(&self.layout(), prefix) {
                return Ok(line.to_owned());
            }
            self.alive()?;
            if Instant::now() > deadline {
                return Err(format!(
                    "the GUI never painted {prefix:?}:\n{}",
                    self.layout()
                ));
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// The window's origin on the output (sway tiles the one window).
    fn origin() -> (f32, f32) {
        let out = Command::new("swaymsg")
            .args(["-t", "get_tree"])
            .output()
            .expect("swaymsg");
        let tree: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        fn find(node: &serde_json::Value) -> Option<(f32, f32)> {
            if node["app_id"] == "com.idanreed.iwilldo" {
                let x = node["rect"]["x"].as_f64()? + node["window_rect"]["x"].as_f64()?;
                let y = node["rect"]["y"].as_f64()? + node["window_rect"]["y"].as_f64()?;
                #[allow(clippy::cast_possible_truncation)]
                return Some((x as f32, y as f32));
            }
            for key in ["nodes", "floating_nodes"] {
                if let Some(children) = node[key].as_array() {
                    for child in children {
                        if let Some(found) = find(child) {
                            return Some(found);
                        }
                    }
                }
            }
            None
        }
        find(&tree).unwrap_or((0.0, 0.0))
    }

    /// Output coordinates of a point of the line's bounds (`fx`, `fy` as
    /// fractions of its width and height).
    fn point(line: &str, fx: f32, fy: f32) -> (i32, i32) {
        let (ox, oy) = Gui::origin();
        let (x, y, w, h) = bounds(line).expect("a layout line with bounds");
        #[allow(clippy::cast_possible_truncation)]
        ((ox + x + w * fx) as i32, (oy + y + h * fy) as i32)
    }

    fn vnc(&self, args: &[String]) {
        let status = Command::new("vncdo")
            .arg("-s")
            .arg(format!("127.0.0.1::{}", self.vnc_port))
            .args(args)
            .status()
            .expect("vncdo");
        assert!(status.success(), "vncdo {args:?}: {status}");
    }

    /// Waits until the layout has no line starting with `prefix `.
    fn await_gone(&mut self, prefix: &str, limit: Duration) -> Result<(), String> {
        let deadline = Instant::now() + limit;
        while find(&self.layout(), prefix).is_some() {
            self.alive()?;
            if Instant::now() > deadline {
                return Err(format!(
                    "the GUI still paints {prefix:?}:\n{}",
                    self.layout()
                ));
            }
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    /// Quick add: the button, the line in the popup, Enter, then Enter again
    /// to drop the task in the list it highlights.
    pub fn capture(&mut self, line: &str) -> Result<(), String> {
        let limit = Duration::from_secs(10);
        self.click("button quick-add")?;
        self.await_line("input line", limit)?;
        self.vnc(&[
            "pause".into(),
            "0.5".into(),
            "type".into(),
            line.into(),
            "pause".into(),
            "0.3".into(),
            "key".into(),
            "enter".into(),
        ]);
        self.await_line("button placing:drop", limit)?;
        self.vnc(&["pause".into(), "0.5".into(), "key".into(), "enter".into()]);
        self.await_gone("button placing:drop", limit)
    }

    /// Clicks the done checkbox of the task titled `title` in the plan.
    pub fn toggle(&mut self, title: &str) -> Result<(), String> {
        self.click(&format!("toggle plan {title}"))
    }

    fn pointer(&self) -> Result<Pointer, String> {
        Pointer::connect(self.vnc_port).map_err(|e| format!("VNC: {e}"))
    }

    /// Moves the pointer onto the layout line starting with `prefix ` (at
    /// `fx`, `fy` of its bounds): scrolls it into sight, and follows it
    /// until it holds still under the pointer. Returns where that is.
    fn aim(
        &mut self,
        pointer: &mut Pointer,
        prefix: &str,
        (fx, fy): (f32, f32),
    ) -> Result<(i32, i32), String> {
        let vnc = |e: std::io::Error| format!("VNC: {e}");
        let limit = Duration::from_secs(10);
        let deadline = Instant::now() + limit;
        let mut last = None;
        while Instant::now() < deadline {
            self.await_line(prefix, limit)?;
            let layout = self.layout();
            let Some(line) = find(&layout, prefix) else {
                continue;
            };
            let at = Gui::point(line, fx, fy);
            if let Some(shows) = shows(&layout, line) {
                let (_, top) = Gui::point(shows, 0.5, 0.0);
                let (_, bottom) = Gui::point(shows, 0.5, 1.0);
                if at.1 <= top || at.1 >= bottom {
                    pointer.move_to(Gui::point(shows, 0.5, 0.5)).map_err(vnc)?;
                    pointer.wheel(at.1 >= bottom).map_err(vnc)?;
                    thread::sleep(Duration::from_millis(200));
                    last = None;
                    continue;
                }
            }
            if last == Some(at) {
                return Ok(at);
            }
            pointer.move_to(at).map_err(vnc)?;
            thread::sleep(Duration::from_millis(200));
            last = Some(at);
        }
        Err(format!(
            "{prefix:?} never held still in sight:\n{}",
            self.layout()
        ))
    }

    /// Clicks the middle of the layout line starting with `prefix `.
    fn click(&mut self, prefix: &str) -> Result<(), String> {
        let mut pointer = self.pointer()?;
        self.aim(&mut pointer, prefix, (0.5, 0.5))?;
        pointer
            .press()
            .and_then(|()| pointer.release())
            .map_err(|e| format!("VNC: {e}"))?;
        // Let wayvnc pass it on before the connection closes.
        thread::sleep(Duration::from_millis(100));
        self.alive()
    }

    /// Drags the task titled `title` (in the plan) onto the bottom of
    /// `date`'s column: press, past gpui's threshold, across, release.
    pub fn drag_to_day(&mut self, title: &str, date: &str) -> Result<(), String> {
        let vnc = |e: std::io::Error| format!("VNC: {e}");
        let pause = || thread::sleep(Duration::from_millis(100));
        let day = format!("list plan day:{date}");
        let mut pointer = self.pointer()?;
        let (x, y) = self.aim(&mut pointer, &format!("row plan {title}"), (0.5, 0.5))?;
        pointer.press().map_err(vnc)?;
        pause();
        pointer.move_to((x + 10, y)).map_err(vnc)?;
        pause();
        let (tx, ty) = Gui::point(&self.await_line(&day, Duration::from_secs(10))?, 0.5, 0.97);
        pointer
            .move_to((x.midpoint(tx), y.midpoint(ty)))
            .map_err(vnc)?;
        pause();
        // Below the list's last row, inside its bounds: `DropAt::List`
        // Bottom (appends).
        self.aim(&mut pointer, &day, (0.5, 0.97))?;
        pointer.release().map_err(vnc)?;
        pause();
        self.alive()
    }
}

impl Drop for Gui {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
