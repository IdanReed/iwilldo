# Track: e2e (M4 H1). T3's multi-device sync step (docs/e2e.md):
#
#   nix run .#e2e-multi-device
#       one server and dev-oidc (in process) and five participants editing
#       one space: two testkit devices, the real `iwilldo` TUI in a pty, the
#       real `iwilldo-desktop` under a private headless sway (real Wayland
#       input through wayvnc), and the app on the emulator running
#       MultiDeviceE2eTest. Live updates are timed; every replica must end
#       equal to the server's. IWILLDO_EMULATOR_PORT picks the emulator
#       (default 5582, T3's; it takes the same lock as android-test-e2e, so
#       the two never share an emulator at once). Logs: target/e2e/.
#
# verify.t3: e2e-multi-device.
{
  pkgs,
  lib,
  craneLib,
  ...
}@ctx:
let
  rust = import ./rust.nix ctx;
  desktop = (import ./desktop.nix ctx).packages;
  android = import ./android.nix ctx;
  adb = "${android.packages.android-sdk}/libexec/android-sdk/platform-tools/adb";

  # The orchestrator (crates/testkit/src/bin/iwilldo-e2e).
  e2e = craneLib.buildPackage (
    rust.commonArgs
    // {
      inherit (rust) cargoArtifacts;
      pname = "iwilldo-e2e";
      cargoExtraArgs = "--locked -p iwilldo-testkit --bin iwilldo-e2e";
      # Its tests run in nix/rust.nix (checks.rust-tests).
      doCheck = false;
      meta.mainProgram = "iwilldo-e2e";
    }
  );

  # The GUI's headless display, as nix/desktop.nix's checks run it: pinned
  # fonts, Mesa's software Vulkan, sway on the headless backend.
  fontsConf = pkgs.makeFontsConf {
    fontDirectories = [
      pkgs.ibm-plex
      pkgs.dejavu_fonts
      pkgs.noto-fonts-color-emoji
    ];
  };
  lavapipe = "${pkgs.mesa}/share/vulkan/icd.d/lvp_icd.x86_64.json";

  multiDevice = pkgs.writeShellApplication {
    name = "e2e-multi-device";
    runtimeInputs = [
      e2e
      desktop.iwilldo
      desktop.iwilldo-desktop
      pkgs.sway
      pkgs.wayvnc
      pkgs.vncdotool
      pkgs.python3
      pkgs.util-linux
      pkgs.coreutils
      pkgs.findutils
      pkgs.gnugrep
      pkgs.git
    ];
    text = ''
      repo="$(git rev-parse --show-toplevel 2>/dev/null || pwd)"
      if [ ! -f "$repo/crates/testkit/Cargo.toml" ]; then
        echo "e2e-multi-device: run me from inside the iwilldo checkout" >&2
        exit 1
      fi
      cache="''${XDG_CACHE_HOME:-$HOME/.cache}/iwilldo"
      port="''${IWILLDO_EMULATOR_PORT:-5582}"
      serial="emulator-$port"
      mkdir -p "$cache"

      # One run per emulator: android-test-e2e's lock (nix/android.nix).
      lock="$cache/e2e-$port.lock"
      if [ "''${IWILLDO_E2E_LOCK:-}" != "$lock" ]; then
        export IWILLDO_E2E_LOCK="$lock"
        flock -n "$lock" true || echo "::: waiting for another run on $serial"
        exec flock -o -w "''${IWILLDO_E2E_LOCK_TIMEOUT:-3600}" "$lock" "$0" "$@"
      fi

      logs="$repo/target/e2e/multi-device"
      rm -rf "$logs"
      mkdir -p "$logs"
      emulator_up() { [ "$(${adb} -s "$serial" get-state 2>/dev/null || true)" = device ]; }

      echo "::: the app and its test APK"
      ${android.apps.android-build.program} assembleDebugAndroidTest \
        >"$logs/android-build.log" 2>&1 || {
        tail -n 60 "$logs/android-build.log" >&2
        echo "e2e-multi-device: the Android build failed ($logs/android-build.log)" >&2
        exit 1
      }
      apks="$repo/shells/android/app/build/outputs/apk"

      work="$(mktemp -d -t iwilldo-e2e.XXXXXX)"
      started=0
      sway_pid=""
      vnc_pid=""
      old_tz=""
      cleanup() {
        if [ -n "$vnc_pid" ]; then kill "$vnc_pid" 2>/dev/null || true; fi
        if [ -n "$sway_pid" ]; then kill "$sway_pid" 2>/dev/null || true; fi
        wait 2>/dev/null || true
        if emulator_up; then
          ${adb} -s "$serial" reverse --remove-all >/dev/null 2>&1 || true
          if [ -n "$old_tz" ]; then ${adb} -s "$serial" shell cmd alarm set-timezone "$old_tz" >/dev/null 2>&1 || true; fi
        fi
        if [ "$started" = 1 ]; then IWILLDO_EMULATOR_PORT="$port" ${android.apps.android-emulator.program} stop; fi
        rm -rf "$work"
      }
      trap cleanup EXIT

      if ! emulator_up; then
        IWILLDO_EMULATOR_PORT="$port" ${android.apps.android-emulator.program} start
        started=1
      fi
      echo "::: install on $serial"
      ${adb} -s "$serial" install -r -t "$apks/debug/app-debug.apk" >/dev/null
      ${adb} -s "$serial" install -r -t "$apks/androidTest/debug/app-debug-androidTest.apk" >/dev/null

      # A zone where it is about noon, on the host and the emulator, so no
      # participant crosses midnight mid-run ("today" is the same for all).
      hour=$((10#$(date -u +%H)))
      off=$((12 - hour))
      if [ "$off" -gt 0 ]; then TZ="Etc/GMT-$off"; elif [ "$off" -lt 0 ]; then TZ="Etc/GMT+$((-off))"; else TZ="Etc/GMT"; fi
      export TZ
      old_tz="$(${adb} -s "$serial" shell getprop persist.sys.timezone | tr -d '\r')"
      echo "::: zone $TZ ($(date +%H:%M) there)"

      # The GUI's headless display.
      export XDG_RUNTIME_DIR="$work/run"
      mkdir -m 700 "$XDG_RUNTIME_DIR"
      unset WAYLAND_DISPLAY DISPLAY SWAYSOCK I3SOCK
      export FONTCONFIG_FILE=${fontsConf}
      export VK_DRIVER_FILES=${lavapipe} VK_ICD_FILENAMES=${lavapipe}
      export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
      printf '%s\n' \
        "output HEADLESS-1 resolution 1280x800 scale 1 bg #000000 solid_color" \
        "default_border none" "default_floating_border none" "xwayland disable" >"$work/sway.conf"
      sway -c "$work/sway.conf" >"$logs/sway.log" 2>&1 &
      sway_pid=$!
      sock="" ipc=""
      for _ in $(seq 200); do
        sock=$(find "$XDG_RUNTIME_DIR" -maxdepth 1 -name 'wayland-*' ! -name '*.lock' -print -quit)
        ipc=$(find "$XDG_RUNTIME_DIR" -maxdepth 1 -name 'sway-ipc.*.sock' -print -quit)
        if [ -n "$sock" ] && [ -n "$ipc" ]; then break; fi
        sleep 0.05
      done
      if [ -z "$sock" ] || [ -z "$ipc" ]; then
        cat "$logs/sway.log" >&2
        echo "e2e-multi-device: sway did not start" >&2
        exit 1
      fi
      export WAYLAND_DISPLAY="''${sock##*/}" SWAYSOCK="$ipc"
      vnc_port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
      wayvnc 127.0.0.1 "$vnc_port" >"$logs/wayvnc.log" 2>&1 &
      vnc_pid=$!
      for _ in $(seq 100); do
        if vncdo -s "127.0.0.1::$vnc_port" pause 0.01 2>/dev/null; then break; fi
        sleep 0.1
      done

      echo "::: iwilldo-e2e (logs in $logs)"
      IWILLDO_E2E_OUT="$logs" \
        IWILLDO_E2E_TUI="$(command -v iwilldo)" \
        IWILLDO_E2E_GUI="$(command -v iwilldo-desktop)" \
        IWILLDO_E2E_VNC="$vnc_port" \
        IWILLDO_E2E_ADB=${adb} \
        IWILLDO_E2E_SERIAL="$serial" \
        iwilldo-e2e
    '';
  };

  app = description: drv: {
    type = "app";
    program = lib.getExe drv;
    meta = { inherit description; };
  };
in
{
  packages.iwilldo-e2e = e2e;
  apps.e2e-multi-device = app "T3: multi-device sync e2e (testkit, TUI, GUI, emulator)" multiDevice;
  verify.t3 = multiDevice;
}
