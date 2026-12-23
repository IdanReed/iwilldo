# Track: desktop (M0 S2-desktop, M2 B4, M3 C2). The desktop binaries and the
# GUI's non-hermetic checks. Guide: docs/desktop.md.
#   packages.iwilldo            the TUI + CLI (`iwilldo`, `iwilldo add`)
#   packages.iwilldo-desktop    the gpui app, wrapped with its runtime libraries
#   Both carry on PATH (after the user's own) what the runtime shells out
#   to: xdg-open (sign-in, links), wl-copy / xclip / xsel (the clipboard),
#   secret-tool (the session in the Secret Service).
#
#   nix run .#desktop-shots -- [--out DIR] [--only REGEX] [--size WxH]
#                              [--config FILE]
#       every fixtures/viewmodels file rendered by the real app (`--fixture`,
#       no core), light and dark, under a private headless sway on lavapipe,
#       one PNG per fixture and theme (capture__* in the quick-add popup);
#       --size sets the screen (1280x800), --config the app's config.toml
#   nix run .#desktop-goldens [-- --only REGEX]
#       desktop-shots compared with crates/desktop/goldens (T2);
#       UPDATE_GOLDENS=1 rewrites the goldens that differ (view the diff
#       first: failures leave shot + diff in target/desktop-shots/failed/)
#   nix run .#desktop-wayland-e2e
#       the real app driven with real Wayland input (wayvnc's virtual pointer
#       and keyboard, scripted with vncdotool): a source click, a drag onto
#       today's column, typing a capture, a key binding, the quick-add popup,
#       a right-click's action menu
#   nix develop .#desktop
#       the headless tools; IWILLDO_DESKTOP_BIN=target/debug/iwilldo-desktop
#       makes the scripts above run a cargo-built binary instead
#
# verify.t2: desktop-goldens + desktop-wayland-e2e.
# verify.t5: desktop-shots into target/ux-shots/gui/.
{
  pkgs,
  lib,
  craneLib,
  root,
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

  # Named after the window's app id (APP_ID in crates/desktop/src/lib.rs), so
  # the running window gets the entry's name and icon.
  desktopItem = pkgs.makeDesktopItem {
    name = "com.idanreed.iwilldo";
    desktopName = "IWillDo";
    comment = "Weekly task planner";
    exec = "iwilldo-desktop";
    icon = "com.idanreed.iwilldo";
    categories = [
      "Office"
      "ProjectManagement"
    ];
    startupWMClass = "com.idanreed.iwilldo";
  };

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
        mkdir -p $out/share/icons/hicolor/scalable/apps
        ln -s ${desktopItem}/share/applications $out/share/applications
        cp ${root + "/crates/desktop/windows/iwilldo.svg"} \
          $out/share/icons/hicolor/scalable/apps/com.idanreed.iwilldo.svg
        # The licence of the font in the binary.
        install -Dm644 ${root + "/crates/desktop/fonts/Inconsolata-LICENSE.txt"} \
          $out/share/licenses/iwilldo-desktop/Inconsolata-LICENSE.txt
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

  # Pinned fonts (gpui's Linux UI font is IBM Plex Sans; DejaVu for symbols;
  # Noto Color Emoji for project icons), so captures don't depend on the
  # machine.
  fontsConf = pkgs.makeFontsConf {
    fontDirectories = [
      pkgs.ibm-plex
      pkgs.dejavu_fonts
      pkgs.noto-fonts-color-emoji
    ];
  };
  # Mesa's software Vulkan driver.
  lavapipe = "${pkgs.mesa}/share/vulkan/icd.d/lvp_icd.x86_64.json";

  # The view-model fixtures the screenshots render (the core exports them).
  fixtures = lib.fileset.toSource {
    root = root + "/fixtures/viewmodels";
    fileset = root + "/fixtures/viewmodels";
  };

  # A private headless sway ($size, 1280x800 unless set; no borders) in
  # $work, its Wayland socket in WAYLAND_DISPLAY and IPC in SWAYSOCK;
  # `desktop_bin` is the app (the packaged one, or $IWILLDO_DESKTOP_BIN).
  # Everything lives in $work; nothing touches the user's session, config or
  # data.
  sway = ''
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

    if [ -n "''${IWILLDO_DESKTOP_BIN:-}" ]; then
      desktop_bin=$(realpath "$IWILLDO_DESKTOP_BIN")
      export LD_LIBRARY_PATH=${lib.makeLibraryPath runtimeLibs}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}
    else
      desktop_bin=iwilldo-desktop
    fi

    # No session bus either: the app would look in the user's keyring.
    unset WAYLAND_DISPLAY DISPLAY SWAYSOCK I3SOCK DBUS_SESSION_BUS_ADDRESS
    export XDG_RUNTIME_DIR="$work/run" HOME="$work/home"
    export XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" XDG_STATE_HOME="$work/state"
    mkdir -m 700 "$XDG_RUNTIME_DIR"
    mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_STATE_HOME"
    export FONTCONFIG_FILE=${fontsConf}
    export VK_DRIVER_FILES=${lavapipe} VK_ICD_FILENAMES=${lavapipe}
    export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1

    # No pointer image in the captures (review D14): hidden at once until a
    # (virtual) pointer moves.
    cat > "$work/sway.conf" <<EOF
    output HEADLESS-1 resolution ''${size:-1280x800} scale 1 bg #000000 solid_color
    default_border none
    default_floating_border none
    xwayland disable
    seat * hide_cursor 1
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
  '';

  # The app on a replica seeded with `iwilldo add` (the e2e checks).
  replica = ''
    replica="$work/replica.db"
    # A space (what a first sync leaves), then captures in it.
    iwilldo --replica "$replica" dev seed-space Personal
    seed() { iwilldo add --replica "$replica" "$1"; }

    # start_app: launch the app and wait until it reports its layout.
    start_app() {
      "$desktop_bin" --replica "$replica" --config "$work/config.toml" \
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

  # The headless tools (the dev shell has these and no packaged app).
  headlessTools = [
    pkgs.sway
    pkgs.grim
    pkgs.jq
    pkgs.wayvnc
    pkgs.vncdotool
    pkgs.python3
    pkgs.sqlite
    pkgs.imagemagick
    pkgs.gawk
    pkgs.gnugrep
    pkgs.gnused
    pkgs.findutils
    pkgs.coreutils
    pkgs.git
  ];
  tools = headlessTools ++ [
    iwilldo
    iwilldo-desktop
  ];

  # The screenshot set: every fixture, light and dark. `inputs` decides
  # which app runs (the packaged one, or $IWILLDO_DESKTOP_BIN in the dev
  # shell).
  mkShots =
    inputs:
    pkgs.writeShellApplication {
      name = "desktop-shots";
      runtimeInputs = inputs;
      text = ''
        out=""
        only=""
        size=1280x800
        config=""
        while [ $# -gt 0 ]; do
          case "$1" in
            --out) out=$2; shift 2 ;;
            --only) only=$2; shift 2 ;;
            --size) size=$2; shift 2 ;;
            --config) config=$(realpath "$2"); shift 2 ;;
            *) echo "usage: desktop-shots [--out DIR] [--only REGEX] [--size WxH] [--config FILE]" >&2; exit 2 ;;
          esac
        done
        repo=$(git rev-parse --show-toplevel 2>/dev/null || pwd)
        # One order everywhere (the glob sorts by locale otherwise).
        export LC_ALL=C
        out=$(realpath -m "''${out:-$repo/target/desktop-shots/latest}")
        fixtures=''${IWILLDO_FIXTURES:-${fixtures}}
        mkdir -p "$out"
        ${sway}

        # What the user had typed in the field when the core made the
        # fixture (a view model holds only the editor's starting text;
        # review D18): `text <typed>`, or `text` for an emptied field.
        typed() {
          case "$1" in
            app__editing_error) echo " text" ;;
            capture__preview) echo " text Call mum @tomorrow" ;;
            capture__another_day) echo " text Call mum #nowhere" ;;
            capture__where) echo " text Fix the shelf" ;;
            dialog__capture) echo " text Buy paint @fri #home/month !r +stash #nowhere" ;;
            *) echo "" ;;
          esac
        }

        # Lists for the two windows: `<name> <theme> <file>[ <extra>]` per
        # line.
        : > "$work/main.list"
        : > "$work/quick.list"
        for file in "$fixtures"/*.json; do
          base=$(basename "$file" .json)
          if [ -n "$only" ] && ! printf '%s\n' "$base" | grep -Eq -- "$only"; then continue; fi
          for theme in light dark; do
            case "$base" in
              capture__*) list="$work/quick.list" ;;
              *) list="$work/main.list" ;;
            esac
            echo "$base.$theme $theme $file$(typed "$base")" >> "$list"
          done
        done
        # The other colour themes (docs/layout.md §Themes; light and dark
        # above are Claude's), one full screen each.
        for theme in gruvbox_dark vs_code_dark tokyo_night catppuccin_mocha \
          gruvbox_light github_light; do
          base=app__plan_week
          if [ -n "$only" ] && ! printf '%s\n' "$base" | grep -Eq -- "$only"; then continue; fi
          echo "$base.$theme $theme $fixtures/$base.json" >> "$work/main.list"
        done
        # Drags held in flight (review D13): the app's own list,
        # `<scene> <fixture> <from> -> <to>/<top|bottom|middle|header>`
        # (iwilldo_desktop::DRAG_SCENES), each shot as
        # `<fixture>.<scene>.<theme>.png`.
        "$desktop_bin" --drag-scenes > "$work/drags"
        while read -r scene base spec; do
          name="$base.$scene"
          if [ -n "$only" ] && ! printf '%s\n' "$name" | grep -Eq -- "$only"; then continue; fi
          for theme in light dark; do
            echo "$name.$theme $theme $fixtures/$base.json drag $spec" >> "$work/main.list"
          done
        done < "$work/drags"

        taken=0
        # shoot <list> [--quick-add]: the app shows each fixture in turn and
        # reports it in $work/ready; each is captured, then the file removed.
        shoot() {
          local list=$1
          shift
          [ -s "$list" ] || return 0
          local want
          want=$(wc -l < "$list")
          rm -f "$work/ready"
          "$desktop_bin" "$@" --config "''${config:-$work/config.toml}" \
            --shots "$list" --ready-file "$work/ready" \
            > "$work/app.log" 2>&1 &
          app_pid=$!
          local n=0
          while [ "$n" -lt "$want" ]; do
            local waited=0
            until [ -s "$work/ready" ]; do
              if ! kill -0 "$app_pid" 2>/dev/null; then
                cat "$work/app.log" >&2
                echo "desktop-shots: the app exited after $n of $want shots" >&2
                exit 1
              fi
              waited=$((waited + 1))
              if [ "$waited" -gt 600 ]; then
                cat "$work/app.log" >&2
                echo "desktop-shots: shot $n never came" >&2
                exit 1
              fi
              sleep 0.05
            done
            read -r index name < "$work/ready"
            if [ "$index" != "$n" ]; then
              echo "desktop-shots: expected shot $n, the app showed $index" >&2
              exit 1
            fi
            grim "$out/$name.png"
            rm -f "$work/ready"
            n=$((n + 1))
            taken=$((taken + 1))
          done
          wait "$app_pid" || true
          app_pid=""
        }
        shoot "$work/main.list"
        shoot "$work/quick.list" --quick-add
        echo "desktop-shots: $taken shots in $out"
      '';
    };
  desktopShots = mkShots tools;
  devShots = mkShots headlessTools;

  # T2: the shots against the committed goldens.
  mkGoldens =
    shots:
    pkgs.writeShellApplication {
      name = "desktop-goldens";
      runtimeInputs = headlessTools ++ [ shots ];
      text = ''
        repo=$(git rev-parse --show-toplevel 2>/dev/null || pwd)
        goldens="$repo/crates/desktop/goldens"
        shots=$(mktemp -d -t iwilldo-shots.XXXXXX)
        trap 'rm -rf "$shots"' EXIT
        desktop-shots --out "$shots" "$@"
        failed_dir="$repo/target/desktop-shots/failed"
        rm -rf "$failed_dir"
        mkdir -p "$goldens"
        # Tolerance: at most 0.1% of the pixels may differ by more than 2% of
        # the colour range (lavapipe and the font rasteriser are deterministic
        # on one machine; this absorbs CPU-dependent antialiasing).
        fuzz="2%"
        matched=0 updated=0 failed=0 total=0
        for shot in "$shots"/*.png; do
          name=$(basename "$shot")
          golden="$goldens/$name"
          total=$((total + 1))
          if [ ! -f "$golden" ]; then
            if [ "''${UPDATE_GOLDENS:-}" = 1 ]; then
              cp "$shot" "$golden"
              echo "NEW     $name"
              updated=$((updated + 1))
            else
              echo "MISSING $name (no golden; UPDATE_GOLDENS=1 writes it)"
              mkdir -p "$failed_dir" && cp "$shot" "$failed_dir/$name"
              failed=$((failed + 1))
            fi
            continue
          fi
          read -r w h < <(magick identify -format '%w %h\n' "$shot")
          limit=$(( w * h / 1000 ))
          diff=$(magick compare -metric AE -fuzz "$fuzz" "$golden" "$shot" "$shots/diff.png" 2>&1 >/dev/null || true)
          diff=''${diff%% *}
          # The count can be fractional: with a fuzz, near misses count in part.
          if [[ "$diff" =~ ^[0-9]+(\.[0-9]+)?$ ]] && awk "BEGIN { exit !($diff <= $limit) }"; then
            matched=$((matched + 1))
          elif [ "''${UPDATE_GOLDENS:-}" = 1 ]; then
            cp "$shot" "$golden"
            echo "UPDATED $name ($diff pixels differ)"
            updated=$((updated + 1))
          else
            mkdir -p "$failed_dir"
            cp "$shot" "$failed_dir/$name"
            [ -f "$shots/diff.png" ] && cp "$shots/diff.png" "$failed_dir/''${name%.png}.diff.png"
            echo "DIFFERS $name ($diff pixels differ, limit $limit): $failed_dir"
            failed=$((failed + 1))
          fi
        done
        echo "desktop-goldens: $matched/$total match, $updated written, $failed failed"
        [ "$failed" -eq 0 ]
      '';
    };
  desktopGoldens = mkGoldens desktopShots;
  devGoldens = mkGoldens devShots;

  waylandE2e = pkgs.writeShellApplication {
    name = "desktop-wayland-e2e";
    runtimeInputs = tools;
    text = ''
      ${sway}
      ${replica}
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

      # 3. Add a task: the button opens the name popup, Enter highlights
      #    where it goes (the open source's first list: the Inbox), Enter
      #    again drops it there. Nothing is added before that.
      read -r ix iy < <(center "button quick-add")
      vnc move "$ix" "$iy" pause 0.1 click 1 pause 0.3
      await_layout "input line"
      vnc pause 0.5 type "Typed on Wayland" pause 0.3 key enter
      await_layout "button placing:drop"
      alive
      [ -z "$(field 'Typed on Wayland' 1)" ] || fail "adding: the task was added before its place was confirmed"
      vnc pause 0.5 key enter
      for _ in $(seq 50); do
        if [ -n "$(field 'Typed on Wayland' 1)" ]; then break; fi
        sleep 0.1
      done
      alive
      [ -n "$(field 'Typed on Wayland' 1)" ] || fail "adding: 'Typed on Wayland' was never added"
      await_layout "row sources Typed on Wayland"
      echo "PASS a name typed in the popup lands in the highlighted list"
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

      # A project for the popup to add to: "New project" under the tree.
      read -r px py < <(center "button tree:new-project")
      vnc move "$px" "$py" pause 0.1 click 1 pause 0.3
      await_layout "input line"
      vnc pause 0.5 type "Garden" pause 0.3 key enter
      await_layout "row sources Garden"

      # 5. The quick-add popup (a layer-shell overlay that takes the
      #    keyboard): a name; Tab and an arrow: today; Tab and a filter: the
      #    project; Enter adds from there and the popup closes itself.
      #    Type only once the popup reports its field on screen (keys sent
      #    before the surface has the keyboard are lost).
      "$desktop_bin" --quick-add --replica "$replica" \
        --ready-file "$work/quick.ready" > "$work/quick.log" 2>&1 &
      quick_pid=$!
      for _ in $(seq 300); do
        [ -s "$work/quick.ready" ] && break
        kill -0 "$quick_pid" 2>/dev/null || break
        sleep 0.1
      done
      kill -0 "$quick_pid" 2>/dev/null || { cat "$work/quick.log" >&2; fail "quick-add: the popup exited"; }
      [ -s "$work/quick.ready" ] || { cat "$work/quick.log" >&2; fail "quick-add: the popup never showed its field"; }
      grep -q "^input line " "$work/quick.ready" || fail "quick-add: no field in the popup's layout"
      sleep 0.3
      # Each vncdo run is a new VNC connection, and wayvnc gives the
      # headless seat its virtual keyboard per connection: pause inside the
      # connection so the popup binds the new keyboard before the first key.
      vnc pause 0.5 type "Popup milk" pause 0.3 key tab pause 0.2 \
        key right pause 0.2 key tab pause 0.2 \
        type "garden" pause 0.3 key down pause 0.2 key up pause 0.3 key enter
      for _ in $(seq 50); do
        if ! kill -0 "$quick_pid" 2>/dev/null; then break; fi
        sleep 0.1
      done
      if kill -0 "$quick_pid" 2>/dev/null; then
        kill "$quick_pid" 2>/dev/null || true
        cat "$work/quick.log" >&2
        fail "quick-add: the popup didn't close after Enter"
      fi
      wait "$quick_pid" || fail "quick-add: the popup exited with an error"
      if [ "$(field 'Popup milk' 2)" != "$today" ]; then
        iwilldo --replica "$replica" dev tasks >&2
        cat "$work/quick.log" >&2
        fail "quick-add: 'Popup milk' isn't on today ($today)"
      fi
      # The open window sees the other process's write.
      await_layout "row plan Popup milk"
      # In the project, not the Inbox.
      read -r px py < <(center "row sources Garden")
      vnc move "$px" "$py" pause 0.1 click 1 pause 0.3
      await_layout "row sources Popup milk"
      alive
      echo "PASS the quick-add popup: a day and a place by keyboard, and the window shows the task there"
      passed=$((passed + 1))

      # 6. A right-click (button 3) on a row opens the core's action menu
      #    for it; a click on an entry runs it on that row.
      read -r rx ry < <(center "row plan alpha")
      vnc move "$rx" "$ry" pause 0.1 click 3 pause 0.3
      await_layout "button choice:Reset schedule"
      alive
      read -r mx my < <(center "button choice:Reset schedule")
      vnc move "$mx" "$my" pause 0.1 click 1 pause 0.3
      for _ in $(seq 50); do
        if [ -z "$(field alpha 2)" ]; then break; fi
        sleep 0.1
      done
      alive
      [ -z "$(field alpha 2)" ] || fail "right-click: alpha is still on '$(field alpha 2)'"
      echo "PASS a right-click opens the row's action menu, whose entry runs on it"
      passed=$((passed + 1))
      kill "$vnc_pid" 2>/dev/null || true

      echo "desktop-wayland-e2e: $passed/6 passed"
    '';
  };

  # T2 steps: the screenshots against the goldens, and real Wayland input.
  verifyT2 = pkgs.writeShellApplication {
    name = "desktop-verify-t2";
    runtimeInputs = [
      desktopGoldens
      waylandE2e
    ];
    text = ''
      desktop-goldens
      desktop-wayland-e2e
      echo "desktop t2: 2/2 steps passed (screenshot goldens, Wayland input e2e)"
    '';
  };

  # T5: the GUI's screenshot set for the UX review.
  verifyT5 = pkgs.writeShellApplication {
    name = "desktop-verify-t5";
    runtimeInputs = [
      desktopShots
      pkgs.git
      pkgs.coreutils
      pkgs.findutils
    ];
    text = ''
      repo=$(git rev-parse --show-toplevel 2>/dev/null || pwd)
      out="$repo/target/ux-shots/gui"
      rm -rf "$out"
      desktop-shots --out "$out"
      count=$(find "$out" -name '*.png' | wc -l)
      echo "desktop t5: $count GUI screenshots in $out"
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
    desktop-shots = app desktopShots;
    desktop-goldens = app desktopGoldens;
    desktop-wayland-e2e = app waylandE2e;
  };
  devShells.desktop = pkgs.mkShell {
    packages = headlessTools ++ [
      devShots
      devGoldens
    ];
  };
  verify = {
    t2 = verifyT2;
    t5 = verifyT5;
  };
}
