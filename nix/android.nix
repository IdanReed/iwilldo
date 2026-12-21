# Track: android (M0 S2-mobile, M2 B5, the M3 C3 shell; Idid's nix/android.nix,
# renamed). The Android SDK (nixpkgs androidenv), the `android` devshell, and
# the scripts behind
#   nix run .#android-build        Rust .so + Kotlin bindings/types + assembleDebug
#   nix run .#android-emulator     headless AVD boot (`-- stop` to stop it)
#   nix run .#android-test-e2e     build, boot if needed, start dev-oidc + the
#                                  server, connectedDebugAndroidTest, check the server
#   nix run .#android-screenshots  Roborazzi goldens: verify | record | compare
#   nix run .#android-ux-shots     T5: the goldens + emulator captures
# plus verify.t2 (JVM + Roborazzi + assembleDebug), verify.t3 (e2e) and
# verify.t5 (ux shots). Pins: docs/adr/0001-toolchain-and-pins.md; the shell:
# docs/android.md.
{
  pkgs,
  lib,
  toolchain,
  root,
  ...
}@ctx:
let
  boltffi = import ./boltffi.nix ctx;
  # dev-oidc and iwilldo-server for the sign-in + sync e2e (docs/server.md).
  server = (import ./server.nix ctx).packages;

  pins = {
    # compileSdk. AGP 9.5.3 supports API 37; Compose 1.13 (BOM 2026.11.01)
    # requires >= 37.1, androidx.core 1.19 >= 37.
    platform = "37.2";
    # AGP 9.5 needs >= 36.0.0. Also the aapt2 we hand to AGP (see `gradle`).
    buildTools = "37.0.0";
    # AGP 9.5's default NDK; also pinned in crates/ffi/boltffi.toml.
    ndk = "28.2.13676358";
    # Emulator image. 37.1/37.2 ship only 16 KB-page (ps16k) images; 37.0 has
    # the plain x86_64 google_apis one.
    imageApi = "37.0";
    imageTag = "google_apis";
    imageAbi = "x86_64";
  };

  androidPkgs = pkgs.androidenv.composeAndroidPackages {
    # androidenv fetches system images per listed platform (where one exists
    # for the requested tag/ABI), so the image's platform is listed too.
    platformVersions = [
      pins.platform
      pins.imageApi
    ];
    buildToolsVersions = [ pins.buildTools ];
    includeNDK = true;
    ndkVersions = [ pins.ndk ];
    includeEmulator = true;
    includeSystemImages = true;
    systemImageTypes = [ pins.imageTag ];
    abiVersions = [ pins.imageAbi ];
    includeCmake = false;
  };
  sdk = androidPkgs.androidsdk;
  sdkRoot = "${sdk}/libexec/android-sdk";
  ndkRoot = "${sdkRoot}/ndk/${pins.ndk}";

  # AGP 9.x needs JDK >= 17; 21 is the LTS it is tested against most.
  jdk = pkgs.jdk21;

  # Gradle from nixpkgs (no wrapper jar in the repo). The NixOS aapt2 fix:
  # AGP otherwise downloads aapt2 from Maven, a generic-Linux binary that
  # can't run on NixOS; point it at the SDK's (patched) one instead.
  gradle = pkgs.writeShellScriptBin "gradle" ''
    exec ${lib.getExe pkgs.gradle_9} \
      -Pandroid.aapt2FromMavenOverride=${sdkRoot}/build-tools/${pins.buildTools}/aapt2 \
      "$@"
  '';

  sdkEnv = {
    ANDROID_HOME = sdkRoot;
    ANDROID_SDK_ROOT = sdkRoot;
    ANDROID_NDK_ROOT = ndkRoot;
    # boltffi and cargo-ndk look here.
    ANDROID_NDK_HOME = ndkRoot;
    JAVA_HOME = jdk.home;
  };

  # Mutable state lives outside the repo and the store, under
  # ~/.cache/iwilldo/ (never Idid's ~/.cache/habits-clone/). Gradle's home (a
  # cache Gradle locks itself), ANDROID_USER_HOME and the AVD (instances run
  # -read-only) are shared by every checkout; build outputs stay in each
  # checkout (cargo's target/, shells/android/**/build).
  cacheEnv = ''
    cache="''${XDG_CACHE_HOME:-$HOME/.cache}/iwilldo"
    export GRADLE_USER_HOME="$cache/gradle"
    export ANDROID_USER_HOME="$cache/android"
    export ANDROID_EMULATOR_HOME="$ANDROID_USER_HOME"
    export ANDROID_AVD_HOME="$cache/avd"
    mkdir -p "$GRADLE_USER_HOME" "$ANDROID_USER_HOME" "$ANDROID_AVD_HOME"
  '';

  # One emulator, on a fixed console port so it never collides with a
  # developer's own emulator (5554) or Idid's (5580), and ANDROID_SERIAL pins
  # tests to it.
  emulatorPrelude = ''
    port="''${IWILLDO_EMULATOR_PORT:-5582}"
    serial="emulator-$port"

    emulator_up() {
      [ "$(adb -s "$serial" get-state 2>/dev/null || true)" = device ]
    }
  '';

  mkScript =
    name: runtimeInputs: text:
    pkgs.writeShellApplication {
      inherit name;
      runtimeInputs = runtimeInputs ++ [
        pkgs.coreutils
        pkgs.git
        pkgs.gnugrep
        pkgs.gawk
      ];
      text = ''
        ${lib.concatStrings (lib.mapAttrsToList (k: v: "export ${k}=${lib.escapeShellArg v}\n") sdkEnv)}
        ${cacheEnv}
        repo="$(git rev-parse --show-toplevel 2>/dev/null || pwd)"
        if [ ! -f "$repo/crates/ffi/boltffi.toml" ]; then
          echo "${name}: run me from inside the iwilldo checkout" >&2
          exit 1
        fi
        ${text}
      '';
    };

  buildInputs = [
    toolchain
    boltffi
    gradle
    jdk
    pkgs.stdenv.cc # host linker for build scripts and proc-macros
  ];

  # Rust → arm64-v8a + x86_64 .so (boltffi drives cargo with the NDK clang,
  # then links its generated JNI glue in) + BoltFFI Kotlin bindings, then the
  # facet-generated Kotlin types (Event, ViewModel, Effect, Requests).
  generate = ''
    echo "::: boltffi pack android"
    (cd "$repo/crates/ffi" && boltffi pack android)
    echo "::: codegen kotlin"
    rm -rf "$repo/shells/android/generated/types"
    cargo run --locked --quiet --manifest-path "$repo/Cargo.toml" \
      -p iwilldo-ffi --features codegen --bin codegen -- \
      kotlin "$repo/shells/android/generated/types"
    # facet_generate also writes a standalone JVM build script; we compile the
    # sources inside :shared instead, and a stray .kts there breaks kotlinc.
    rm -f "$repo/shells/android/generated/types/build.gradle.kts"
  '';

  gradleRun = ''
    gradle_run() {
      (cd "$repo/shells/android" && gradle --no-daemon --console=plain "$@")
    }

    # test_counts <label> <JUnit XML dir>: prints the pass counts of every
    # <testsuite> in the directory (a connected run writes several suites per
    # file); fails when there are none.
    test_counts() {
      local files tests failed
      shopt -s nullglob
      files=("$2"/*.xml)
      shopt -u nullglob
      if [ "''${#files[@]}" -eq 0 ]; then
        echo "$1: no test results in $2" >&2
        return 1
      fi
      # sum_attr <regex>: the sum of the matching attributes over every suite.
      sum_attr() {
        grep -ho '<testsuite [^>]*' "''${files[@]}" | grep -oE " ($1)=\"[0-9]*\"" |
          grep -o '[0-9]*' | awk '{ s += $1 } END { print s + 0 }'
      }
      tests=$(sum_attr tests)
      failed=$(sum_attr 'failures|errors')
      skipped=$(sum_attr skipped)
      echo "::: $1: $((tests - failed - skipped))/$tests passed ($skipped skipped)"
      [ "$failed" -eq 0 ]
    }
  '';

  androidBuild = mkScript "android-build" buildInputs ''
    ${generate}
    ${gradleRun}
    echo "::: gradle assembleDebug"
    gradle_run assembleDebug "$@"
    ls -l "$repo"/shells/android/app/build/outputs/apk/debug/*.apk
  '';

  androidEmulator = mkScript "android-emulator" [ sdk pkgs.procps ] ''
    ${emulatorPrelude}
    avd="iwilldo-api${lib.replaceStrings [ "." ] [ "_" ] pins.imageApi}"
    emulator_log="$cache/emulator-$port.log"

    # The launcher execs into qemu, which keeps these arguments.
    emulator_running() { pgrep -f -- "-avd $avd -port $port " >/dev/null; }

    case "''${1:-start}" in
      stop)
        if emulator_up; then adb -s "$serial" emu kill >/dev/null 2>&1 || true; fi
        for _ in $(seq 60); do
          emulator_running || break
          sleep 0.5
        done
        if emulator_running; then pkill -f -- "-avd $avd -port $port " || true; fi
        echo "$serial stopped"
        exit 0
        ;;
      start) ;;
      *)
        echo "usage: android-emulator [start|stop]" >&2
        exit 2
        ;;
    esac

    if emulator_up; then
      echo "$serial already running"
      exit 0
    fi

    # Hand-written AVD (no avdmanager/JDK needed); recreated if the SDK path moved.
    sysdir="system-images/android-${pins.imageApi}/${pins.imageTag}/${pins.imageAbi}/"
    if ! grep -qsF "$ANDROID_SDK_ROOT" "$ANDROID_AVD_HOME/$avd.avd/.sdk"; then
      rm -rf "''${ANDROID_AVD_HOME:?}/$avd.avd"
      mkdir -p "$ANDROID_AVD_HOME/$avd.avd"
      printf '%s\n' \
        "avd.ini.encoding=UTF-8" \
        "path=$ANDROID_AVD_HOME/$avd.avd" \
        "target=android-${pins.imageApi}" > "$ANDROID_AVD_HOME/$avd.ini"
      printf '%s\n' \
        "AvdId=$avd" \
        "avd.ini.displayname=$avd" \
        "abi.type=${pins.imageAbi}" \
        "hw.cpu.arch=x86_64" \
        "hw.cpu.ncore=4" \
        "hw.ramSize=4096" \
        "disk.dataPartition.size=6G" \
        "image.sysdir.1=$sysdir" \
        "tag.id=${pins.imageTag}" \
        "hw.lcd.width=1080" \
        "hw.lcd.height=2400" \
        "hw.lcd.density=420" \
        "hw.keyboard=yes" \
        "hw.gpu.enabled=yes" \
        "hw.gpu.mode=swiftshader_indirect" \
        "fastboot.forceColdBoot=yes" > "$ANDROID_AVD_HOME/$avd.avd/config.ini"
      echo "$ANDROID_SDK_ROOT" > "$ANDROID_AVD_HOME/$avd.avd/.sdk"
    fi

    if [ ! -w /dev/kvm ]; then
      echo "android-emulator: /dev/kvm is not writable; the emulator needs KVM" >&2
      exit 1
    fi

    adb start-server >/dev/null
    if emulator_running; then
      # Booting (or shutting down) from an earlier call: just wait for it.
      echo "::: $avd is already starting as $serial"
    else
      echo "::: booting $avd as $serial (log: $emulator_log)"
      # -read-only: tracks share the AVD; each instance gets a scratch copy
      # (several may run at once on different ports).
      nohup emulator -avd "$avd" -port "$port" -read-only \
        -no-window -gpu swiftshader_indirect -no-snapshot-save \
        -no-boot-anim -no-audio -no-metrics \
        >"$emulator_log" 2>&1 &
    fi

    deadline=$((SECONDS + ''${IWILLDO_EMULATOR_BOOT_TIMEOUT:-420}))
    until [ "$(adb -s "$serial" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; do
      if [ "$SECONDS" -ge 5 ] && ! emulator_running; then
        echo "android-emulator: emulator exited during boot; tail of $emulator_log:" >&2
        tail -n 40 "$emulator_log" >&2
        exit 1
      fi
      if [ "$SECONDS" -ge "$deadline" ]; then
        echo "android-emulator: boot timed out; tail of $emulator_log:" >&2
        tail -n 40 "$emulator_log" >&2
        pkill -f -- "-avd $avd -port $port " || true
        exit 1
      fi
      sleep 3
    done

    # Steadier UI tests.
    for s in window_animation_scale transition_animation_scale animator_duration_scale; do
      adb -s "$serial" shell settings put global "$s" 0
    done
    echo "$serial booted in ''${SECONDS}s"
  '';

  # One run per emulator at a time: the emulator, the `adb reverse` ports and
  # the backend ports are per emulator, and a second run would install its
  # APK mid-run. Another checkout's run makes this one wait. The lock is held
  # by flock itself (-o), so the adb server or an emulator this run starts
  # doesn't inherit it.
  emulatorLock = name: ''
    lock="$cache/e2e-$port.lock"
    if [ "''${IWILLDO_E2E_LOCK:-}" != "$lock" ]; then
      export IWILLDO_E2E_LOCK="$lock"
      flock -n "$lock" true || echo "::: waiting for another ${name} on $serial"
      exec flock -o -w "''${IWILLDO_E2E_LOCK_TIMEOUT:-3600}" "$lock" "$0" "$@"
    fi
  '';

  # T3: the instrumented suite on the emulator against the real Rust core,
  # with a local dev-oidc + iwilldo-server for the sign-in and sync e2e
  # (`adb reverse`: the app uses 127.0.0.1). The backend ports follow the
  # emulator's (5582 → 15582 and 15583), so tracks on other emulators don't
  # collide. Extra arguments go to Gradle (a filtered run skips the server
  # check).
  androidTestE2e =
    mkScript "android-test-e2e"
      (
        buildInputs
        ++ [
          sdk
          server.iwilldo-server
          server.dev-oidc
          pkgs.curl
          pkgs.util-linux
        ]
      )
      ''
        ${emulatorPrelude}
        ${emulatorLock "android-test-e2e"}
        logs="$cache/e2e/$(printf '%s' "$repo" | sha256sum | cut -c1-12)"
        mkdir -p "$logs"

        ${generate}
        ${gradleRun}

        server_port="''${IWILLDO_E2E_SERVER_PORT:-$((port + 10000))}"
        oidc_port="''${IWILLDO_E2E_OIDC_PORT:-$((port + 10001))}"
        issuer="http://127.0.0.1:$oidc_port/application/o/iwilldo/"
        backend="$(mktemp -d -t iwilldo-e2e.XXXXXX)"
        started=0
        pids=()
        cleanup() {
          for pid in "''${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
          wait 2>/dev/null || true
          if emulator_up; then
            adb -s "$serial" reverse --remove "tcp:$oidc_port" >/dev/null 2>&1 || true
            adb -s "$serial" reverse --remove "tcp:$server_port" >/dev/null 2>&1 || true
          fi
          rm -rf "$backend"
          if [ "$started" = 1 ]; then ${lib.getExe androidEmulator} stop; fi
        }
        trap cleanup EXIT

        # Held by something outside the lock: its dev-oidc would answer the
        # readiness check below.
        for p in "$oidc_port" "$server_port"; do
          if (exec 3<>"/dev/tcp/127.0.0.1/$p") 2>/dev/null; then
            echo "android-test-e2e: 127.0.0.1:$p is in use; set IWILLDO_E2E_OIDC_PORT / IWILLDO_E2E_SERVER_PORT" >&2
            exit 1
          fi
        done

        echo "::: dev-oidc ($issuer) and iwilldo-server (127.0.0.1:$server_port), logs in $logs"
        dev-oidc serve --listen "127.0.0.1:$oidc_port" --key "$backend/oidc-key.json" \
          2>"$logs/dev-oidc.log" &
        pids+=("$!")
        for _ in $(seq 100); do
          curl -fsS "''${issuer}.well-known/openid-configuration" >/dev/null 2>&1 && break
          sleep 0.1
        done
        IWILLDO_DATA_DIR="$backend/data" IWILLDO_LISTEN="127.0.0.1:$server_port" \
          IWILLDO_OIDC_ISSUER="$issuer" IWILLDO_OIDC_AUDIENCE=iwilldo IWILLDO_TZ=UTC \
          iwilldo-server serve 2>"$logs/server.log" &
        pids+=("$!")
        for _ in $(seq 100); do
          iwilldo-server healthcheck "127.0.0.1:$server_port" 2>/dev/null && break
          sleep 0.1
        done
        iwilldo-server healthcheck "127.0.0.1:$server_port"

        if ! emulator_up; then
          ${lib.getExe androidEmulator} start
          started=1
        fi
        adb -s "$serial" reverse "tcp:$oidc_port" "tcp:$oidc_port" >/dev/null
        adb -s "$serial" reverse "tcp:$server_port" "tcp:$server_port" >/dev/null

        # ANDROID_SERIAL keeps AGP off any other attached device.
        export ANDROID_SERIAL="$serial"
        results="$repo/shells/android/app/build/outputs/androidTest-results/connected/debug"
        rm -rf "$results" "$logs/failures"
        adb -s "$serial" shell rm -rf /data/local/tmp/iwilldo-failures
        echo "::: gradle connectedDebugAndroidTest on $serial"
        status=0
        gradle_run connectedDebugAndroidTest \
          "-Pandroid.testInstrumentationRunnerArguments.devOidcIssuer=$issuer" \
          "-Pandroid.testInstrumentationRunnerArguments.syncServer=http://127.0.0.1:$server_port" \
          "-Pandroid.testInstrumentationRunnerArguments.notClass=com.idanreed.iwilldo.UxShotsTest" \
          "$@" || status=$?
        echo "::: reports: $repo/shells/android/app/build/reports/androidTests/connected/"
        # Screens captured where a wait timed out (FailureShots).
        if adb -s "$serial" shell ls /data/local/tmp/iwilldo-failures/ 2>/dev/null | grep -q png; then
          mkdir -p "$logs/failures"
          adb -s "$serial" pull /data/local/tmp/iwilldo-failures/. "$logs/failures/" >/dev/null
          echo "::: failure screens: $logs/failures/"
        fi
        test_counts "android-test-e2e (instrumented, $serial)" "$results"
        [ "$status" -eq 0 ] || exit "$status"

        if [ "$#" -gt 0 ]; then
          echo "::: filtered run: skipping the server-side sync check"
          exit 0
        fi
        # SignInSyncTest signed in as alice, created a task and synced it.
        echo "::: the server has the task the app synced"
        token="$(dev-oidc mint --key "$backend/oidc-key.json" --issuer "$issuer" --sub alice --email alice@example.com)"
        curl -fsS "http://127.0.0.1:$server_port/api/v1/sync" \
          -H "Authorization: Bearer $token" -H 'Content-Type: application/json' \
          -d '{"api_version":1,"node":1,"spaces":[]}' >"$backend/pull.json"
        if ! grep -q '"Synced from Android"' "$backend/pull.json"; then
          echo "android-test-e2e: the server has no 'Synced from Android' task for alice" >&2
          head -c 2000 "$backend/pull.json" >&2
          exit 1
        fi
        echo "::: server check passed: 1/1"
      '';

  # T2: JVM unit tests (Robolectric + the Roborazzi goldens of every view
  # model fixture, light and dark), then the APK.
  verifyT2 = mkScript "android-verify-t2" buildInputs ''
    ${generate}
    ${gradleRun}
    results="$repo/shells/android/app/build/test-results/testDebugUnitTest"
    rm -rf "$results"
    echo "::: gradle testDebugUnitTest (unit + screenshot tests) assembleDebug"
    status=0
    gradle_run testDebugUnitTest assembleDebug || status=$?
    test_counts "android JVM unit tests" "$results"
    [ "$status" -eq 0 ] || exit "$status"
    echo "::: android screenshots: $(find "$repo/shells/android/app/src/test/screenshots" -name '*.png' | wc -l) goldens verified"
    echo "::: android assembleDebug: $(ls "$repo"/shells/android/app/build/outputs/apk/debug/*.apk)"
  '';

  # Screenshot goldens (shells/android/app/src/test/screenshots). `record`
  # rewrites them: view every changed image before committing (CLAUDE.md).
  androidScreenshots = mkScript "android-screenshots" buildInputs ''
    ${generate}
    ${gradleRun}
    case "''${1:-verify}" in
      verify) gradle_run testDebugUnitTest --tests 'com.idanreed.iwilldo.screenshots.*' ;;
      record)
        # Roborazzi copies build/intermediates/roborazzi back into the golden
        # dir whenever the test task is up to date, so images of removed
        # cases would come back: start from an empty cache.
        rm -rf "$repo/shells/android/app/build/intermediates/roborazzi"
        gradle_run testDebugUnitTest --tests 'com.idanreed.iwilldo.screenshots.*' \
          -Proborazzi.test.record=true --rerun-tasks
        ;;
      compare)
        gradle_run testDebugUnitTest --tests 'com.idanreed.iwilldo.screenshots.*' -Proborazzi.test.compare=true
        echo "::: diffs: $repo/shells/android/app/build/outputs/roborazzi/"
        ;;
      *)
        echo "usage: android-screenshots [verify|record|compare]" >&2
        exit 2
        ;;
    esac
  '';

  # T5: the Roborazzi set (every fixture, light and dark, verified against
  # the goldens first) and emulator captures of the real app (UxShotsTest),
  # under target/ux-shots/android/ for the UX reviewer.
  androidUxShots =
    mkScript "android-ux-shots"
      (
        buildInputs
        ++ [
          sdk
          pkgs.util-linux
        ]
      )
      ''
        ${emulatorPrelude}
        ${emulatorLock "android-ux-shots"}
        ${generate}
        ${gradleRun}
        out="$repo/target/ux-shots/android"
        rm -rf "$out"
        mkdir -p "$out/roborazzi" "$out/emulator"

        echo "::: roborazzi (verify)"
        gradle_run testDebugUnitTest --tests 'com.idanreed.iwilldo.screenshots.*'
        cp "$repo"/shells/android/app/src/test/screenshots/*.png "$out/roborazzi/"

        started=0
        cleanup() {
          if [ "$started" = 1 ]; then ${lib.getExe androidEmulator} stop; fi
        }
        trap cleanup EXIT
        if ! emulator_up; then
          ${lib.getExe androidEmulator} start
          started=1
        fi
        export ANDROID_SERIAL="$serial"
        adb -s "$serial" shell rm -rf /data/local/tmp/iwilldo-ux
        echo "::: emulator captures (UxShotsTest on $serial)"
        gradle_run connectedDebugAndroidTest \
          "-Pandroid.testInstrumentationRunnerArguments.class=com.idanreed.iwilldo.UxShotsTest" \
          "-Pandroid.testInstrumentationRunnerArguments.uxShots=1"
        adb -s "$serial" pull /data/local/tmp/iwilldo-ux/. "$out/emulator/" >/dev/null
        adb -s "$serial" shell rm -rf /data/local/tmp/iwilldo-ux
        echo "::: android ux shots: $(find "$out/roborazzi" -name '*.png' | wc -l) roborazzi + $(find "$out/emulator" -name '*.png' | wc -l) emulator images in $out"
        [ "$(find "$out/emulator" -name '*.png' | wc -l)" -gt 0 ]
      '';

  app = description: drv: {
    type = "app";
    program = lib.getExe drv;
    meta = { inherit description; };
  };

  # The CLI and the runtime crate must be the same release.
  lockedBoltffi =
    let
      lock = builtins.fromTOML (builtins.readFile (root + "/Cargo.lock"));
      matches = builtins.filter (p: p.name == "boltffi") lock.package;
    in
    if matches == [ ] then null else (builtins.head matches).version;
in
{
  packages = {
    inherit boltffi;
    android-sdk = sdk;
  };

  checks = {
    boltffi-cli = boltffi;
    boltffi-version-pin = pkgs.runCommand "boltffi-version-pin" { } ''
      if [ "${toString lockedBoltffi}" != "${boltffi.version}" ]; then
        echo "boltffi CLI ${boltffi.version} != boltffi crate ${toString lockedBoltffi} in Cargo.lock" >&2
        echo "bump nix/boltffi.nix and crates/ffi/Cargo.toml together (docs/adr/0001)" >&2
        exit 1
      fi
      touch $out
    '';
  };

  apps = {
    android-build = app "Rust .so, Kotlin bindings and types, then gradle assembleDebug" androidBuild;
    android-emulator = app "Boot the headless test emulator (-- stop to stop it)" androidEmulator;
    android-test-e2e = app "Instrumented tests on the emulator against the real Rust core (T3)" androidTestE2e;
    android-screenshots = app "Roborazzi goldens: verify (default), record or compare" androidScreenshots;
    android-ux-shots = app "T5: the Roborazzi set and emulator captures under target/ux-shots/android" androidUxShots;
  };

  devShells.android = pkgs.mkShell (
    sdkEnv
    // {
      packages = buildInputs ++ [
        sdk
        pkgs.cargo-ndk
        pkgs.cargo-nextest
      ];
      shellHook = cacheEnv;
    }
  );

  verify = {
    t2 = verifyT2;
    t3 = androidTestE2e;
    t5 = androidUxShots;
  };
}
