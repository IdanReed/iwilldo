# Track: desktop (M0 spike S2-desktop, M2 B4). The desktop binaries and the
# GUI's non-hermetic checks:
#   packages.iwilldo            the TUI + CLI (`iwilldo`, `iwilldo add`)
#   packages.iwilldo-desktop    the gpui app, wrapped with its runtime libraries
#   Both carry on PATH (after the user's own) what the runtime shells out
#   to: xdg-open (sign-in, links), wl-copy / xclip / xsel (the clipboard),
#   secret-tool (the session in the Secret Service).
#   nix run .#desktop-shot -- <out.png>
#       the real app on a seeded temp replica under a headless sway on
#       lavapipe; fails if it crashes or the capture is blank
#   nix run .#desktop-wayland-e2e
#       the real app under the same compositor, driven with real Wayland input
#       (wayvnc's virtual pointer and keyboard, scripted with vncdotool): a
#       source click, a drag from the sources pane onto today's plan column,
#       typing a capture, a key binding; checks the replica afterwards
#       (`iwilldo dev tasks`)
# verify.t2 runs both. Guides: docs/runtime.md, docs/spikes/s2-desktop.md.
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

  # Tools the runtime runs (suffixed: the user's own come first).
  runtimeTools = with pkgs; [
    xdg-utils
    wl-clipboard
    xclip
    xsel
    libsecret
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
          --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath runtimeLibs} \
          --suffix PATH : ${lib.makeBinPath runtimeTools}
      '';

  iwilldo =
    pkgs.runCommand "iwilldo"
      {
        nativeBuildInputs = [ pkgs.makeWrapper ];
        meta.mainProgram = "iwilldo";
      }
      ''
        mkdir -p $out/bin
        makeWrapper ${bins}/bin/iwilldo $out/bin/iwilldo \
          --suffix PATH : ${lib.makeBinPath runtimeTools}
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
    mkdir -m 700 "$XDG_RUNTIME_DIR"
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
    # A space (what a first sync leaves), then captures in it.
    iwilldo --replica "$replica" dev seed-space Personal
    seed() { iwilldo add --replica "$replica" "$1"; }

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
    # await_layout <line prefix>: until the painted layout has that element
    # (the app rewrites the file whenever its layout changes).
    await_layout() {
      for _ in $(seq 100); do
        if grep -q "^$1 " "$work/ready" 2>/dev/null; then return 0; fi
        sleep 0.1
      done
      cat "$work/ready" >&2
      echo "the layout never showed '$1'" >&2
      exit 1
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
    pkgs.wayvnc
    pkgs.vncdotool
    pkgs.python3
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
      seed "Buy milk"
      seed "Write the M2 runtime report !g"
      seed "Book the dentist @tomorrow"
      seed "Call the plumber @today !r"
      seed "Water the plants @today"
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
      seed "alpha"
      seed "bravo"
      seed "delta @today"
      start_app
      # field <title> <n>: that task's nth column in `iwilldo dev tasks`
      # (2 day, 3 day position, 4 done).
      field() { iwilldo --replica "$replica" dev tasks | awk -F '\t' -v t="$1" -v n="$2" '$1 == t { print $n }'; }
      day_list() { iwilldo --replica "$replica" dev tasks | awk -F '\t' -v d="$1" '$2 == d { print $1 }' | paste -sd, -; }
      fail() {
        echo "$1" >&2
        cat "$work/app.log" >&2
        exit 1
      }
      today=$(field delta 2)
      [ -n "$today" ] || fail "seeding: delta has no day"
      passed=0

      # Input: the headless seat has no devices, so wayvnc provides a
      # virtual pointer and keyboard (wlr virtual-pointer / virtual-keyboard)
      # and vncdotool drives them. The app sees ordinary wl_pointer and
      # wl_keyboard events.
      port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
      wayvnc 127.0.0.1 "$port" > "$work/wayvnc.log" 2>&1 &
      vnc_pid=$!
      vnc() { vncdo -s "127.0.0.1::$port" "$@"; }
      for _ in $(seq 100); do
        if vnc pause 0.01 2>/dev/null; then break; fi
        if ! kill -0 "$vnc_pid" 2>/dev/null; then
          cat "$work/wayvnc.log" >&2
          echo "wayvnc exited" >&2
          exit 1
        fi
        sleep 0.1
      done

      # 1. A click on the Inbox source lists its tasks in the sources pane.
      await_layout "row sources Inbox"
      read -r sx sy < <(center "row sources Inbox")
      vnc move "$sx" "$sy" pause 0.1 click 1 pause 0.3
      await_layout "row sources alpha"
      alive
      echo "PASS a click on the Inbox source lists its tasks"
      passed=$((passed + 1))

      # 2. A pointer drag, alpha (sources) onto the lower half of delta
      #    (today's plan column): press, move past gpui's threshold, across,
      #    release. The core schedules alpha today, after delta.
      read -r fx fy < <(center "row sources alpha")
      read -r tx ty < <(center "row plan delta")
      ty=$((ty + 7))
      vnc move "$fx" "$fy" pause 0.2 mousedown 1 pause 0.1 \
        move $((fx + 10)) "$fy" pause 0.1 \
        move $(((fx + tx) / 2)) $(((fy + ty) / 2)) pause 0.1 \
        move "$tx" "$ty" pause 0.3 mouseup 1
      for _ in $(seq 50); do
        if [ "$(day_list "$today")" = "delta,alpha" ]; then break; fi
        sleep 0.1
      done
      alive
      order=$(day_list "$today")
      [ "$order" = "delta,alpha" ] || fail "drag: expected today = delta,alpha, got '$order'"
      echo "PASS pointer drag from the sources onto today (today = $order)"
      passed=$((passed + 1))

      # 3. Click the text line, type a capture, Enter.
      read -r ix iy < <(center "input")
      vnc move "$ix" "$iy" pause 0.1 click 1 pause 0.3 type "Typed on Wayland" pause 0.2 key enter
      for _ in $(seq 50); do
        if [ -n "$(field 'Typed on Wayland' 1)" ]; then break; fi
        sleep 0.1
      done
      alive
      [ -n "$(field 'Typed on Wayland' 1)" ] || fail "typing: 'Typed on Wayland' was never captured"
      echo "PASS typing into the line captures a task"
      passed=$((passed + 1))

      # 4. A default key binding: click bravo to focus it, then space
      #    toggles it done.
      await_layout "row sources bravo"
      read -r bx by < <(center "row sources bravo")
      vnc move "$bx" "$by" pause 0.1 click 1 pause 0.3 key space
      for _ in $(seq 50); do
        if [ "$(field bravo 4)" = 1 ]; then break; fi
        sleep 0.1
      done
      alive
      [ "$(field bravo 4)" = 1 ] || fail "keymap: space did not toggle bravo"
      echo "PASS click + space toggles the focused task"
      passed=$((passed + 1))
      kill "$vnc_pid" 2>/dev/null || true

      echo "desktop-wayland-e2e: $passed/4 passed"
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
      echo "desktop t2: 2/2 steps passed (headless screenshot, Wayland input e2e 4/4)"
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
