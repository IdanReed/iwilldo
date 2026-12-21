# Track: desktop (M0 spike S2-desktop). The desktop binaries and the GUI's
# non-hermetic checks:
#   packages.iwilldo            the TUI + CLI (`iwilldo`, `iwilldo add`)
#   packages.iwilldo-desktop    the gpui app, wrapped with its runtime libraries
#   nix run .#desktop-shot -- <out.png>
#       the real app on a seeded temp replica under a headless sway on
#       lavapipe; fails if it crashes or the capture is blank
#   nix run .#desktop-wayland-e2e
#       the real app under the same compositor, driven with real Wayland input:
#       a pointer drag (sway seat commands) and typing (wtype); checks the
#       replica afterwards
# verify.t2 runs both. The spike: docs/spikes/s2-desktop.md.
{
  pkgs,
  lib,
  craneLib,
  ...
}@ctx:
let
  rust = import ./rust.nix ctx;

  bins = craneLib.buildPackage (
    rust.commonArgs
    // {
      inherit (rust) cargoArtifacts;
      pname = "iwilldo-desktop-bins";
      cargoExtraArgs = "--locked -p iwilldo-tui -p iwilldo-desktop";
      doCheck = false;
    }
  );

  # Loaded at run time (dlopen) by gpui's Wayland/X11 backends and wgpu.
  runtimeLibs = with pkgs; [
    wayland
    libxkbcommon
    vulkan-loader
    fontconfig
    freetype
    libx11
    libxcb
    libxcursor
    libxi
    libxrandr
  ];

  iwilldo-desktop =
    pkgs.runCommand "iwilldo-desktop"
      {
        nativeBuildInputs = [ pkgs.makeWrapper ];
        meta.mainProgram = "iwilldo-desktop";
      }
      ''
        mkdir -p $out/bin
        makeWrapper ${bins}/bin/iwilldo-desktop $out/bin/iwilldo-desktop \
          --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath runtimeLibs}
      '';

  iwilldo = pkgs.runCommand "iwilldo" { meta.mainProgram = "iwilldo"; } ''
    mkdir -p $out/bin
    ln -s ${bins}/bin/iwilldo $out/bin/iwilldo
  '';

  # Pinned fonts (gpui's Linux UI font is IBM Plex Sans), so captures don't
  # depend on the machine.
  fontsConf = pkgs.makeFontsConf {
    fontDirectories = [
      pkgs.ibm-plex
      pkgs.dejavu_fonts
    ];
  };
  # Mesa's software Vulkan driver.
  lavapipe = "${pkgs.mesa}/share/vulkan/icd.d/lvp_icd.x86_64.json";

  # Shared by both scripts: a private headless sway (1280x800, no borders) in
  # $work, its Wayland socket in WAYLAND_DISPLAY and IPC in SWAYSOCK, and the
  # app on a replica seeded with `iwilldo add`. Everything lives in $work;
  # nothing touches the user's session, config or data.
  headless = ''
    work=$(mktemp -d -t iwilldo-headless.XXXXXX)
    sway_pid=""
    app_pid=""
    cleanup() {
      if [ -n "$app_pid" ]; then kill "$app_pid" 2>/dev/null || true; fi
      if [ -n "$sway_pid" ]; then kill "$sway_pid" 2>/dev/null || true; fi
      wait 2>/dev/null || true
      rm -rf "$work"
    }
    trap cleanup EXIT

    unset WAYLAND_DISPLAY DISPLAY SWAYSOCK I3SOCK
    export XDG_RUNTIME_DIR="$work/run" HOME="$work/home"
    export XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" XDG_STATE_HOME="$work/state"
    mkdir -p -m 700 "$XDG_RUNTIME_DIR"
    mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_STATE_HOME"
    export FONTCONFIG_FILE=${fontsConf}
    export VK_DRIVER_FILES=${lavapipe} VK_ICD_FILENAMES=${lavapipe}
    export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1

    cat > "$work/sway.conf" <<'EOF'
    output HEADLESS-1 resolution 1280x800 scale 1 bg #000000 solid_color
    default_border none
    default_floating_border none
    xwayland disable
    EOF
    sway -c "$work/sway.conf" > "$work/sway.log" 2>&1 &
    sway_pid=$!
    for _ in $(seq 200); do
      sock=$(find "$XDG_RUNTIME_DIR" -maxdepth 1 -name 'wayland-*' ! -name '*.lock' -print -quit)
      ipc=$(find "$XDG_RUNTIME_DIR" -maxdepth 1 -name 'sway-ipc.*.sock' -print -quit)
      if [ -n "$sock" ] && [ -n "$ipc" ]; then break; fi
      if ! kill -0 "$sway_pid" 2>/dev/null; then
        cat "$work/sway.log" >&2
        echo "sway exited" >&2
        exit 1
      fi
      sleep 0.05
    done
    if [ -z "$sock" ] || [ -z "$ipc" ]; then
      cat "$work/sway.log" >&2
      echo "sway did not start" >&2
      exit 1
    fi
    export WAYLAND_DISPLAY="''${sock##*/}" SWAYSOCK="$ipc"

    replica="$work/replica.db"
    seed() { iwilldo add --replica "$replica" --list "$1" "$2"; }

    # start_app: launch the app and wait until it reports its layout.
    start_app() {
      iwilldo-desktop --replica "$replica" --config "$work/config.toml" \
        --ready-file "$work/ready" > "$work/app.log" 2>&1 &
      app_pid=$!
      for _ in $(seq 600); do
        [ -s "$work/ready" ] && return 0
        if ! kill -0 "$app_pid" 2>/dev/null; then
          cat "$work/app.log" >&2
          echo "iwilldo-desktop exited before drawing" >&2
          exit 1
        fi
        sleep 0.1
      done
      cat "$work/app.log" >&2
      echo "iwilldo-desktop never reported a drawn frame" >&2
      exit 1
    }
    alive() {
      if ! kill -0 "$app_pid" 2>/dev/null; then
        cat "$work/app.log" >&2
        echo "iwilldo-desktop crashed" >&2
        exit 1
      fi
    }
    # Window content origin on the output (sway tiles the one window).
    window_origin() {
      swaymsg -t get_tree | jq -r '
        [recurse(.nodes[]?, .floating_nodes[]?)
         | select(.app_id == "com.idanreed.iwilldo")][0]
        | "\(.rect.x + .window_rect.x) \(.rect.y + .window_rect.y)"'
    }
    # center <layout line prefix>: output coordinates of that element's center.
    center() {
      read -r ox oy < <(window_origin)
      awk -v key="$1" -v ox="$ox" -v oy="$oy" '
        index($0, key " ") == 1 {
          n = split($0, f, " ")
          printf "%d %d\n", ox + f[n-3] + f[n-1] / 2, oy + f[n-2] + f[n] / 2
          found = 1; exit
        }
        END { if (!found) exit 1 }' "$work/ready"
    }
  '';

  tools = [
    pkgs.sway
    pkgs.grim
    pkgs.jq
    pkgs.wtype
    pkgs.sqlite
    pkgs.imagemagick
    pkgs.gawk
    pkgs.findutils
    pkgs.coreutils
    iwilldo
    iwilldo-desktop
  ];

  desktopShot = pkgs.writeShellApplication {
    name = "desktop-shot";
    runtimeInputs = tools;
    text = ''
      out=''${1:?usage: desktop-shot <out.png>}
      out=$(realpath -m "$out")
      ${headless}
      seed inbox "Buy milk"
      seed inbox "Write the M0 spike report"
      seed inbox "Book the dentist"
      seed today "Call the plumber"
      seed today "Water the plants"
      start_app
      alive
      grim "$out"
      alive
      colors=$(magick identify -format '%k' "$out")
      read -r w h < <(magick identify -format '%w %h\n' "$out")
      echo "desktop-shot: $out (''${w}x''${h}, $colors colours)"
      if [ "$colors" -lt 16 ]; then
        echo "desktop-shot: the capture is blank ($colors colours)" >&2
        exit 1
      fi
    '';
  };

  waylandE2e = pkgs.writeShellApplication {
    name = "desktop-wayland-e2e";
    runtimeInputs = tools;
    text = ''
      ${headless}
      seed inbox "alpha"
      seed inbox "bravo"
      seed today "delta"
      start_app
      list_of() { sqlite3 "$replica" "SELECT list FROM tasks WHERE title = '$1'"; }
      passed=0

      # 1. A pointer drag, alpha (Inbox) onto the lower half of delta (Today),
      #    as real wl_pointer events from the compositor's seat.
      read -r fx fy < <(center "row inbox 0")
      read -r tx ty < <(center "row today 0")
      ty=$((ty + 8))
      swaymsg -q seat seat0 cursor set "$fx" "$fy"
      sleep 0.2
      swaymsg -q seat seat0 cursor press button1
      for step in 1 2 3 4 5 6 7 8; do
        swaymsg -q seat seat0 cursor set $((fx + (tx - fx) * step / 8)) $((fy + (ty - fy) * step / 8))
        sleep 0.05
      done
      sleep 0.2
      swaymsg -q seat seat0 cursor release button1
      for _ in $(seq 50); do [ "$(list_of alpha)" = today ] && break; sleep 0.1; done
      alive
      order=$(sqlite3 "$replica" "SELECT group_concat(title, ',') FROM (SELECT title FROM tasks WHERE list = 'today' ORDER BY ord, id)")
      if [ "$order" != "delta,alpha" ]; then
        echo "drag: expected Today = delta,alpha, got '$order'" >&2
        cat "$work/app.log" >&2
        exit 1
      fi
      echo "PASS pointer drag Inbox -> Today (Today = $order)"
      passed=$((passed + 1))

      # 2. Typing into the input with a virtual keyboard (wl_keyboard), Enter.
      read -r ix iy < <(center "input")
      swaymsg -q seat seat0 cursor set "$ix" "$iy"
      swaymsg -q seat seat0 cursor press button1
      swaymsg -q seat seat0 cursor release button1
      sleep 0.3
      wtype "Typed on Wayland"
      sleep 0.2
      wtype -k Return
      for _ in $(seq 50); do [ "$(list_of 'Typed on Wayland')" = inbox ] && break; sleep 0.1; done
      alive
      if [ "$(list_of 'Typed on Wayland')" != inbox ]; then
        echo "typing: 'Typed on Wayland' never reached the Inbox" >&2
        cat "$work/app.log" >&2
        exit 1
      fi
      echo "PASS typing into the input adds to the Inbox"
      passed=$((passed + 1))

      # 3. A key binding from the default keymap: click bravo to focus the
      #    lists, then space toggles it done.
      read -r bx by < <(center "row inbox 0")
      swaymsg -q seat seat0 cursor set "$bx" "$by"
      swaymsg -q seat seat0 cursor press button1
      swaymsg -q seat seat0 cursor release button1
      sleep 0.3
      wtype -k space
      for _ in $(seq 50); do [ "$(sqlite3 "$replica" "SELECT done FROM tasks WHERE title = 'bravo'")" = 1 ] && break; sleep 0.1; done
      alive
      if [ "$(sqlite3 "$replica" "SELECT done FROM tasks WHERE title = 'bravo'")" != 1 ]; then
        echo "keymap: space did not toggle bravo" >&2
        cat "$work/app.log" >&2
        exit 1
      fi
      echo "PASS click + space toggles the focused task"
      passed=$((passed + 1))

      echo "desktop-wayland-e2e: $passed/3 passed"
    '';
  };

  # T2 steps: the screenshot (to a temp file) and the Wayland input checks.
  verifyT2 = pkgs.writeShellApplication {
    name = "desktop-verify-t2";
    runtimeInputs = [
      desktopShot
      waylandE2e
      pkgs.coreutils
    ];
    text = ''
      shot=$(mktemp -t iwilldo-shot.XXXXXX.png)
      trap 'rm -f "$shot"' EXIT
      desktop-shot "$shot"
      desktop-wayland-e2e
      echo "desktop t2: 2/2 steps passed (headless screenshot, Wayland input e2e)"
    '';
  };

  app = drv: {
    type = "app";
    program = lib.getExe drv;
  };
in
{
  packages = {
    inherit iwilldo iwilldo-desktop;
  };
  apps = {
    iwilldo = app iwilldo;
    iwilldo-desktop = app iwilldo-desktop;
    desktop-shot = app desktopShot;
    desktop-wayland-e2e = app waylandE2e;
  };
  verify.t2 = verifyT2;
}
