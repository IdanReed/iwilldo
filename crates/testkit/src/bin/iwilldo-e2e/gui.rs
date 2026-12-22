//! The real GUI (`iwilldo-desktop`) under the headless compositor the e2e
//! script started (its `WAYLAND_DISPLAY`, `SWAYSOCK`), driven with real
//! Wayland input through wayvnc (`vncdo`): it types captures into its text
//! line, clicks checkboxes and drags rows onto plan days. Where things are
//! comes from its `--ready-file` (the painted layout, rewritten on change).

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::tui::isolate;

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
        gui.await_line("input line", Duration::from_secs(60))?;
        // The plan opens on Today; the edits need the days after it too.
        let mode = gui.await_line("button plan-mode:two-weeks", Duration::from_secs(10))?;
        gui.click(&mode)?;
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
            if let Some(line) = self
                .layout()
                .lines()
                .find(|l| l.starts_with(&format!("{prefix} ")))
            {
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

    /// Types a capture into the text line and presses Enter.
    pub fn capture(&mut self, line: &str) -> Result<(), String> {
        let input = self.await_line("input line", Duration::from_secs(10))?;
        let (x, y) = Gui::point(&input, 0.5, 0.5);
        self.vnc(&[
            "move".into(),
            x.to_string(),
            y.to_string(),
            "pause".into(),
            "0.1".into(),
            "click".into(),
            "1".into(),
            "pause".into(),
            "0.3".into(),
            "type".into(),
            line.into(),
            "pause".into(),
            "0.2".into(),
            "key".into(),
            "enter".into(),
        ]);
        self.alive()
    }

    /// Clicks the done checkbox of the task titled `title` in the plan.
    pub fn toggle(&mut self, title: &str) -> Result<(), String> {
        let toggle = self.await_line(&format!("toggle plan {title}"), Duration::from_secs(10))?;
        self.click(&toggle)
    }

    /// Clicks the middle of a layout line's bounds.
    fn click(&mut self, line: &str) -> Result<(), String> {
        let (x, y) = Gui::point(line, 0.5, 0.5);
        self.vnc(&[
            "move".into(),
            x.to_string(),
            y.to_string(),
            "pause".into(),
            "0.1".into(),
            "click".into(),
            "1".into(),
        ]);
        self.alive()
    }

    /// Drags the task titled `title` (in the plan) onto the bottom of
    /// `date`'s column: press, past gpui's threshold, across, release.
    pub fn drag_to_day(&mut self, title: &str, date: &str) -> Result<(), String> {
        let row = self.await_line(&format!("row plan {title}"), Duration::from_secs(10))?;
        let list = self.await_line(&format!("list plan day:{date}"), Duration::from_secs(10))?;
        let (fx, fy) = Gui::point(&row, 0.5, 0.5);
        // Below the list's last row, inside its bounds: `DropAt::List`
        // Bottom (appends).
        let (tx, ty) = Gui::point(&list, 0.5, 0.97);
        let mid = |a: i32, b: i32| ((a + b) / 2).to_string();
        self.vnc(&[
            "move".into(),
            fx.to_string(),
            fy.to_string(),
            "pause".into(),
            "0.2".into(),
            "mousedown".into(),
            "1".into(),
            "pause".into(),
            "0.1".into(),
            "move".into(),
            (fx + 10).to_string(),
            fy.to_string(),
            "pause".into(),
            "0.1".into(),
            "move".into(),
            mid(fx, tx),
            mid(fy, ty),
            "pause".into(),
            "0.1".into(),
            "move".into(),
            tx.to_string(),
            ty.to_string(),
            "pause".into(),
            "0.3".into(),
            "mouseup".into(),
            "1".into(),
        ]);
        self.alive()
    }
}

impl Drop for Gui {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
