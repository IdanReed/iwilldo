# Track: android (M0 S2-mobile, M2 B5, the M3 C3 shell, M5 D2 release; Idid's
# nix/android.nix, renamed). The Android SDK (nixpkgs androidenv), the `android`
# devshell, and the scripts behind
#   nix run .#android-build        Rust .so + Kotlin bindings/types + assembleDebug
#   nix run .#android-release      release .so + signed assembleRelease → shells/android/out/
#   nix run .#android-release-selftest  android-release with throwaway keys (in T2)
#   nix run .#android-emulator     headless AVD boot (`-- stop` to stop it)
#   nix run .#android-test-e2e     build, boot if needed, start dev-oidc + the
#                                  server, connectedDebugAndroidTest, check the server
#   nix run .#android-screenshots  Roborazzi goldens: verify | record | compare
#   nix run .#android-ux-shots     T5: the goldens + emulator captures
#   nix run .#android-perf         start and frame times, large dataset
# plus verify.t2 (JVM + Roborazzi + assembleDebug + the release self-test),
# verify.t3 (e2e) and verify.t5 (ux shots). Pins:
# docs/adr/0001-toolchain-and-pins.md; the shell: docs/android.md.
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
  # `packFlags`: "--release" builds the .so with cargo's release profile.
  generateWith = packFlags: ''
    echo "::: boltffi pack android ${packFlags}"
    (cd "$repo/crates/ffi" && boltffi pack android ${packFlags})
    echo "::: codegen kotlin"
    rm -rf "$repo/shells/android/generated/types"
    cargo run --locked --quiet --manifest-path "$repo/Cargo.toml" \
      -p iwilldo-ffi --features codegen --bin codegen -- \
      kotlin "$repo/shells/android/generated/types"
    # facet_generate also writes a standalone JVM build script; we compile the
    # sources inside :shared instead, and a stray .kts there breaks kotlinc.
    rm -f "$repo/shells/android/generated/types/build.gradle.kts"
    # facet_generate doesn't escape Kotlin's keywords: a field named `when`
    # (CaptureSheetVm) needs backticks (\x60), unlike `when (…) {` and `when {`.
    find "$repo/shells/android/generated/types" -name '*.kt' -exec \
      sed -i -E '/^[[:space:]]*(\/\/|\*|\/\*)/! s/\bwhen\b([^ (]| [^({])/\x60when\x60\1/g' {} +
  '';
  generate = generateWith "";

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

  # The release key's certificate: SHA-256, lowercase hex without colons
  # (docs/android.md "Releases"). [CONFIRM] null until the user has created
  # the release keystore and pinned its fingerprint here. Pinned,
  # android-release refuses a keystore or an APK signed by anything else:
  # phones only update an app signed by the key they installed it with.
  # Unpinned, it accepts any key but the Android debug key and says so, and
  # the release workflow (IWILLDO_RELEASE_REQUIRE_PIN=1) refuses.
  releaseCertSha256 = null;
  buildToolsDir = "${sdkRoot}/build-tools/${pins.buildTools}";

  # The pre-build check of the signing properties (android-release, and the
  # android-release-signing check below). java.util.Properties and
  # java.security.KeyStore read them as Gradle and AGP do. It fails with one
  # line saying what is wrong, or prints the key's certificate SHA-256.
  releaseSigning =
    let
      source = pkgs.writeText "ReleaseSigning.java" ''
        import java.io.File;
        import java.io.FileInputStream;
        import java.io.IOException;
        import java.io.InputStream;
        import java.security.KeyStore;
        import java.security.MessageDigest;
        import java.security.cert.X509Certificate;
        import java.util.ArrayList;
        import java.util.Collections;
        import java.util.HexFormat;
        import java.util.List;
        import java.util.Locale;
        import java.util.Properties;

        /**
         * release-signing <properties file> [[<source>=]<SHA-256>...]
         *
         * Checks the release signing properties (docs/android.md "Releases"):
         * storeFile (relative to the properties file, or absolute),
         * storePassword, keyAlias and keyPassword are set; the keystore opens
         * with storePassword; keyAlias is a private key that keyPassword
         * unlocks; it isn't the Android debug key; its certificate's SHA-256
         * equals every expected one (colons and case don't matter). Prints
         * that SHA-256 (lowercase hex) on stdout, the key's details on
         * stderr; otherwise exits 1 with the reason on stderr.
         */
        public final class ReleaseSigning {
          private static final String[] KEYS = {"storeFile", "storePassword", "keyAlias", "keyPassword"};

          private static final class Refused extends Exception {
            private static final long serialVersionUID = 1L;

            Refused(String message) {
              super(message);
            }
          }

          public static void main(String[] args) {
            if (args.length < 1) {
              System.err.println("usage: release-signing <properties file> [[<source>=]<SHA-256>...]");
              System.exit(2);
            }
            try {
              System.out.println(check(new File(args[0]), List.of(args).subList(1, args.length)));
            } catch (Refused e) {
              System.err.println("release signing: " + e.getMessage());
              System.exit(1);
            }
          }

          private static String normalize(String sha256) {
            return sha256.replace(":", "").strip().toLowerCase(Locale.ROOT);
          }

          private static String check(File propertiesFile, List<String> expected) throws Refused {
            if (!propertiesFile.isFile()) {
              throw new Refused("no release signing properties at " + propertiesFile);
            }
            Properties properties = new Properties();
            try (InputStream in = new FileInputStream(propertiesFile)) {
              properties.load(in);
            } catch (IOException | IllegalArgumentException e) {
              throw new Refused("cannot read " + propertiesFile + ": " + e.getMessage());
            }
            List<String> missing = new ArrayList<>();
            for (String key : KEYS) {
              String value = properties.getProperty(key);
              if (value == null || value.isBlank()) {
                missing.add(key);
              }
            }
            if (!missing.isEmpty()) {
              throw new Refused(propertiesFile + " must set " + String.join(", ", missing));
            }

            File store = new File(properties.getProperty("storeFile"));
            if (!store.isAbsolute()) {
              store = new File(propertiesFile.getAbsoluteFile().getParentFile(), store.getPath());
            }
            if (!store.isFile()) {
              throw new Refused("the release keystore " + store + " does not exist");
            }
            KeyStore keyStore;
            try {
              keyStore = KeyStore.getInstance(store, properties.getProperty("storePassword").toCharArray());
            } catch (Exception e) {
              throw new Refused("cannot open the keystore " + store + " with storePassword: " + e.getMessage());
            }

            String alias = properties.getProperty("keyAlias");
            KeyStore.Entry entry;
            try {
              if (!keyStore.containsAlias(alias)) {
                throw new Refused("the keystore " + store + " has no key '" + alias + "' (its aliases: "
                    + String.join(", ", Collections.list(keyStore.aliases())) + ")");
              }
              if (!keyStore.isKeyEntry(alias)) {
                throw new Refused("'" + alias + "' in " + store + " is a certificate, not a private key");
              }
              entry = keyStore.getEntry(alias,
                  new KeyStore.PasswordProtection(properties.getProperty("keyPassword").toCharArray()));
            } catch (Refused e) {
              throw e;
            } catch (Exception e) {
              throw new Refused("cannot unlock the key '" + alias + "' in " + store + " with keyPassword: " + e);
            }
            if (!(entry instanceof KeyStore.PrivateKeyEntry key)
                || !(key.getCertificate() instanceof X509Certificate certificate)) {
              throw new Refused("'" + alias + "' in " + store + " is not a private key with an X.509 certificate");
            }

            String subject = certificate.getSubjectX500Principal().getName();
            String sha256;
            try {
              sha256 = HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(certificate.getEncoded()));
            } catch (Exception e) {
              throw new Refused("cannot hash the certificate of '" + alias + "': " + e);
            }
            System.err.println("release key '" + alias + "' in " + store + ": " + subject
                + ", valid until " + certificate.getNotAfter().toInstant() + ", certificate SHA-256 " + sha256);
            if (subject.matches("(?i)(.*,)?\\s*CN=Android Debug\\s*(,.*)?")) {
              throw new Refused("'" + alias + "' in " + store + " is the Android debug key (" + subject + ")");
            }

            for (String argument : expected) {
              int split = argument.lastIndexOf('=');
              String source = split < 0 ? "the expected certificate" : argument.substring(0, split);
              String pin = normalize(split < 0 ? argument : argument.substring(split + 1));
              if (!pin.matches("[0-9a-f]{64}")) {
                throw new Refused(source + " is not a SHA-256 fingerprint: '" + argument.substring(split + 1) + "'");
              }
              if (!pin.equals(sha256)) {
                throw new Refused("the key '" + alias + "' in " + store + " has the certificate SHA-256 " + sha256
                    + ", but " + source + " pins " + pin);
              }
            }
            return sha256;
          }
        }
      '';
      classes = pkgs.runCommand "iwilldo-release-signing-classes" { nativeBuildInputs = [ jdk ]; } ''
        cp ${source} ReleaseSigning.java
        mkdir -p $out
        javac -Xlint:all -Werror -d $out ReleaseSigning.java
      '';
    in
    pkgs.writeShellApplication {
      name = "release-signing";
      text = ''
        exec ${jdk}/bin/java -cp ${classes} ReleaseSigning "$@"
      '';
    };

  # The signed release APK (Idid's android-release): the signing properties
  # from $IWILLDO_RELEASE_PROPERTIES checked first (release-signing, against
  # the pin), then release .so's (cargo's release profile), assembleRelease
  # (app/build.gradle.kts signs it), and the APK checked: the package, not
  # debuggable, exactly the core's ABIs, signed by that key alone. Then
  # <out>/iwilldo-<versionName>.apk with a .sha256 beside it.
  # IWILLDO_RELEASE_CERT_SHA256 adds an expected certificate (it can't
  # replace the pin); IWILLDO_RELEASE_REQUIRE_PIN=1 refuses to run unpinned.
  # Extra arguments go to Gradle. `out` is a shell word.
  mkAndroidRelease =
    {
      name,
      pin,
      out,
    }:
    mkScript name
      (
        buildInputs
        ++ [
          releaseSigning
          pkgs.gnused
          pkgs.unzip
        ]
      )
      ''
        refuse() {
          echo "${name}: $*" >&2
          exit 1
        }

        props="''${IWILLDO_RELEASE_PROPERTIES:-}"
        if [ -z "$props" ]; then
          refuse "IWILLDO_RELEASE_PROPERTIES is not set: it names the release signing properties (docs/android.md \"Releases\")"
        fi
        if [ ! -f "$props" ]; then
          refuse "no release signing properties at $props (IWILLDO_RELEASE_PROPERTIES)"
        fi
        # Gradle runs in shells/android: hand it an absolute path.
        props="$(realpath "$props")"
        export IWILLDO_RELEASE_PROPERTIES="$props"

        expected=()
        pinned=${lib.escapeShellArg (toString pin)}
        if [ -n "$pinned" ]; then
          expected+=("the pin in nix/android.nix=$pinned")
        fi
        if [ -n "''${IWILLDO_RELEASE_CERT_SHA256:-}" ]; then
          expected+=("IWILLDO_RELEASE_CERT_SHA256=$IWILLDO_RELEASE_CERT_SHA256")
        fi
        if [ -z "$pinned" ]; then
          if [ "''${IWILLDO_RELEASE_REQUIRE_PIN:-0}" = 1 ]; then
            refuse "no release certificate is pinned (releaseCertSha256 in nix/android.nix), and IWILLDO_RELEASE_REQUIRE_PIN=1"
          fi
          if [ "''${#expected[@]}" -eq 0 ]; then
            echo "${name}: WARNING: no release certificate is pinned (releaseCertSha256 in nix/android.nix, [CONFIRM]); any key but the debug key passes" >&2
          else
            echo "${name}: WARNING: no release certificate is pinned (releaseCertSha256 in nix/android.nix, [CONFIRM]); checking IWILLDO_RELEASE_CERT_SHA256 only" >&2
          fi
        fi

        echo "::: release key"
        if ! cert="$(release-signing "$props" "''${expected[@]}")"; then
          refuse "the release key was refused (above); nothing was built"
        fi

        ${generateWith "--release"}
        ${gradleRun}
        apk="$repo/shells/android/app/build/outputs/apk/release/app-release.apk"
        rm -f "$apk"
        echo "::: gradle assembleRelease"
        gradle_run assembleRelease "$@"
        if [ ! -f "$apk" ]; then
          refuse "no signed APK at $apk"
        fi

        echo "::: the APK"
        badging="$(${buildToolsDir}/aapt2 dump badging "$apk")"
        badge() { printf '%s\n' "$badging" | sed -n "s/^package: .* $1='\([^']*\)'.*/\1/p"; }
        package="$(printf '%s\n' "$badging" | sed -n "s/^package: name='\([^']*\)'.*/\1/p")"
        version="$(badge versionName)"
        code="$(badge versionCode)"
        abis="$(printf '%s\n' "$badging" | sed -n 's/^native-code: //p')"
        if [ "$package" != com.idanreed.iwilldo ]; then
          refuse "$apk is the package '$package', not com.idanreed.iwilldo"
        fi
        if [ -z "$version" ] || [ -z "$code" ]; then
          refuse "no versionName or versionCode in $apk"
        fi
        if printf '%s\n' "$badging" | grep -q '^application-debuggable'; then
          refuse "$apk is debuggable"
        fi
        # The ABIs the core is built for (crates/ffi/boltffi.toml, abiFilters).
        if [ "$abis" != "'arm64-v8a' 'x86_64'" ]; then
          refuse "$apk has the native code $abis, not exactly 'arm64-v8a' 'x86_64'"
        fi
        entries="$(unzip -Z1 "$apk")"
        for abi in arm64-v8a x86_64; do
          if ! printf '%s\n' "$entries" | grep -qx "lib/$abi/libiwilldo_ffi.so"; then
            refuse "$apk lacks lib/$abi/libiwilldo_ffi.so"
          fi
        done

        echo "::: apksigner verify --print-certs"
        if ! certs="$(${buildToolsDir}/apksigner verify --verbose --print-certs "$apk")"; then
          printf '%s\n' "$certs" >&2
          refuse "$apk does not verify"
        fi
        printf '%s\n' "$certs" | grep -E '^Verified using .*: true$|^Number of signers|[Ss]igner.*certificate (DN|SHA-256 digest):'
        # Every signer line names one certificate.
        signers="$(printf '%s\n' "$certs" | sed -n 's/.*[Ss]igner.*certificate SHA-256 digest: //p' | sort -u)"
        if [ "$signers" != "$cert" ]; then
          refuse "$apk is not signed by the release key ($cert) alone: $(printf '%s' "$signers" | tr '\n' ' ')"
        fi

        out=${out}
        mkdir -p "$out"
        name="iwilldo-$version"
        cp "$apk" "$out/$name.apk.part"
        mv "$out/$name.apk.part" "$out/$name.apk"
        (cd "$out" && sha256sum "$name.apk" >"$name.sha256")
        echo "::: $out/$name.apk: com.idanreed.iwilldo $version (versionCode $code), $abis, $(stat -c %s "$out/$name.apk") bytes"
        echo "::: signed by $cert''${pinned:+ (pinned)}"
        echo "::: sha256 $(cut -d' ' -f1 "$out/$name.sha256")"
      '';

  androidRelease = mkAndroidRelease {
    name = "android-release";
    pin = releaseCertSha256;
    out = ''"$repo/shells/android/out"'';
  };

  # android-release end to end (T2), with throwaway keys made in a temp dir,
  # never a real one. It runs an unpinned copy of android-release that
  # writes to the temp dir: shells/android/out never holds a
  # throwaway-signed APK, and pinning the real key doesn't stop the test
  # (the pin check itself is release-signing's, in the T1 check above).
  # Three refusals that must come before anything is built, then the build,
  # its .sha256 and apksigner's certificate.
  androidReleaseSelftest =
    let
      unpinned = mkAndroidRelease {
        name = "android-release-unpinned";
        pin = null;
        out = ''"''${IWILLDO_RELEASE_OUT:?}"'';
      };
    in
    mkScript "android-release-selftest" [ jdk unpinned ] ''
      unset IWILLDO_RELEASE_PROPERTIES IWILLDO_RELEASE_CERT_SHA256 IWILLDO_RELEASE_REQUIRE_PIN
      tmp="$(mktemp -d -t iwilldo-release-selftest.XXXXXX)"
      trap 'rm -rf "$tmp"' EXIT
      pw="selftest-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
      # keystore <alias>: a throwaway PKCS12 key; prints its certificate's SHA-256
      keystore() {
        keytool -genkeypair -keystore "$tmp/$1.jks" -storetype PKCS12 -storepass "$pw" -keypass "$pw" \
          -alias "$1" -keyalg RSA -keysize 2048 -validity 1 \
          -dname "CN=IWillDo release self-test $1 (throwaway), O=test" >/dev/null 2>&1
        keytool -exportcert -keystore "$tmp/$1.jks" -storepass "$pw" -alias "$1" | sha256sum | cut -d' ' -f1
      }
      good="$(keystore throwaway)"
      other="$(keystore other)"
      printf '%s\n' storeFile=throwaway.jks "storePassword=$pw" keyAlias=throwaway "keyPassword=$pw" \
        >"$tmp/release.properties"
      export IWILLDO_RELEASE_OUT="$tmp/out"
      passed=0

      # refused <name> <message> <env arguments...>
      refused() {
        local name=$1 message=$2
        shift 2
        if env "$@" android-release-unpinned >"$tmp/log" 2>&1; then
          cat "$tmp/log" >&2
          echo "android-release-selftest: FAIL $name: accepted" >&2
          exit 1
        fi
        if ! grep -qF -- "$message" "$tmp/log" || grep -q '^::: boltffi' "$tmp/log"; then
          cat "$tmp/log" >&2
          echo "android-release-selftest: FAIL $name: not refused with '$message' before the build" >&2
          exit 1
        fi
        echo "::: refused, as it should be ($name): $(grep -F -- "$message" "$tmp/log" | head -n 1)"
        passed=$((passed + 1))
      }
      refused "no properties" "IWILLDO_RELEASE_PROPERTIES is not set" -u IWILLDO_RELEASE_PROPERTIES
      refused "another certificate" "IWILLDO_RELEASE_CERT_SHA256 pins $other" \
        "IWILLDO_RELEASE_PROPERTIES=$tmp/release.properties" "IWILLDO_RELEASE_CERT_SHA256=$other"
      refused "unpinned, the pin required" "IWILLDO_RELEASE_REQUIRE_PIN=1" \
        "IWILLDO_RELEASE_PROPERTIES=$tmp/release.properties" IWILLDO_RELEASE_REQUIRE_PIN=1

      echo "::: the release build, signed with the throwaway key"
      IWILLDO_RELEASE_PROPERTIES="$tmp/release.properties" IWILLDO_RELEASE_CERT_SHA256="$good" \
        android-release-unpinned
      shopt -s nullglob
      apks=("$tmp"/out/iwilldo-*.apk)
      shopt -u nullglob
      if [ "''${#apks[@]}" -ne 1 ]; then
        echo "android-release-selftest: FAIL want one APK in $tmp/out, got ''${#apks[@]}" >&2
        exit 1
      fi
      (cd "$tmp/out" && sha256sum -c "$(basename "''${apks[0]}" .apk).sha256")
      certs="$(${buildToolsDir}/apksigner verify --print-certs "''${apks[0]}")"
      signers="$(printf '%s\n' "$certs" | sed -n 's/.*[Ss]igner.*certificate SHA-256 digest: //p' | sort -u)"
      if [ "$signers" != "$good" ]; then
        printf '%s\n' "$certs" >&2
        echo "android-release-selftest: FAIL the signers aren't the throwaway certificate $good alone" >&2
        exit 1
      fi
      echo "::: apksigner verify --print-certs: signed by the throwaway certificate $good"
      passed=$((passed + 1))
      echo "::: android-release-selftest: $passed/4 passed"
      [ "$passed" -eq 4 ]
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

  # docs/perf.md "Android": the release build (throwaway key) on the emulator
  # with the bench's large dataset: cold starts to the tasks on screen, then
  # frame times while scrolling, ticking off and dragging. Prints numbers;
  # the software GPU and the machine's load are in them, so it isn't a check.
  # IWILLDO_PERF_APK skips the build. `-- speed` compiles the app ahead of
  # time first, as a phone does overnight.
  androidPerf =
    let
      unpinned = mkAndroidRelease {
        name = "android-release-perf";
        pin = null;
        out = ''"''${IWILLDO_RELEASE_OUT:?}"'';
      };
    in
    mkScript "android-perf"
      (
        buildInputs
        ++ [
          sdk
          jdk
          unpinned
          pkgs.gnugrep
          pkgs.gnused
          pkgs.python3
          pkgs.util-linux
        ]
      )
      ''
        ${emulatorPrelude}
        ${emulatorLock "android-perf"}
        tmp="$(mktemp -d -t iwilldo-android-perf.XXXXXX)"
        started=0
        pkg=com.idanreed.iwilldo
        cleanup() {
          if emulator_up; then adb -s "$serial" uninstall "$pkg" >/dev/null 2>&1 || true; fi
          if [ "$started" = 1 ]; then ${lib.getExe androidEmulator} stop; fi
          rm -rf "$tmp"
        }
        trap cleanup EXIT

        apk="''${IWILLDO_PERF_APK:-}"
        if [ -z "$apk" ]; then
          pw="perf-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
          keytool -genkeypair -keystore "$tmp/key.jks" -storetype PKCS12 -storepass "$pw" -keypass "$pw" \
            -alias perf -keyalg RSA -keysize 2048 -validity 1 \
            -dname "CN=IWillDo performance run (throwaway), O=test" >/dev/null 2>&1
          printf '%s\n' storeFile=key.jks "storePassword=$pw" keyAlias=perf "keyPassword=$pw" >"$tmp/release.properties"
          IWILLDO_RELEASE_OUT="$tmp/out" IWILLDO_RELEASE_PROPERTIES="$tmp/release.properties" android-release-perf
          apk="$(echo "$tmp"/out/iwilldo-*.apk)"
        fi
        (cd "$repo" && nix run .#bench -- "--replica=$tmp/iwilldo.db")

        if ! emulator_up; then
          ${lib.getExe androidEmulator} start
          started=1
        fi
        adb() { command adb -s "$serial" "$@"; }
        # The release app isn't debuggable: root puts the replica in place.
        adb root >/dev/null
        adb wait-for-device
        adb uninstall "$pkg" >/dev/null 2>&1 || true
        adb install "$apk" >/dev/null
        data="/data/data/$pkg"
        owner="$(adb shell stat -c %u "$data" | tr -d '\r')"
        adb shell mkdir -p "$data/databases"
        for f in "$tmp"/iwilldo.db*; do adb push "$f" "$data/databases/" >/dev/null; done
        adb shell chown -R "$owner:$owner" "$data/databases"
        adb shell restorecon -R "$data/databases"
        if [ "''${1:-}" = speed ]; then adb shell cmd package compile -m speed -f "$pkg"; fi
        python3 -I ${./android-perf.py} "$serial" "$pkg" "$repo/target/android-perf"
      '';

  # T2: JVM unit tests (Robolectric + the Roborazzi goldens of every view
  # model fixture, light and dark), then the APK, then the release self-test.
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
    # The release path (docs/android.md "Releases"), with throwaway keys.
    ${lib.getExe androidReleaseSelftest}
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
    release-signing = releaseSigning;
  };

  checks = {
    # release-signing's refusals and acceptances, on throwaway keystores
    # generated here (never a real key). android-release runs it before
    # building, so these are its pre-build refusal paths.
    android-release-signing =
      pkgs.runCommand "android-release-signing"
        {
          nativeBuildInputs = [
            jdk
            releaseSigning
          ];
        }
        ''
          export HOME="$TMPDIR"
          cd "$TMPDIR"
          mkdir keys
          # gen <keystore> <alias> <dname> [<store type> [<key password>]]
          gen() {
            keytool -genkeypair -keystore "$1" -storetype "''${4:-PKCS12}" \
              -storepass storepw -keypass "''${5:-storepw}" -alias "$2" \
              -keyalg RSA -keysize 2048 -validity 2 -dname "$3" >/dev/null
          }
          # sha <keystore> <alias>: keytool's DER export, hashed
          sha() {
            keytool -exportcert -keystore "$1" -storepass storepw -alias "$2" | sha256sum | cut -d' ' -f1
          }
          # props <file> <key=value>...
          props() {
            local file=$1
            shift
            printf '%s\n' "$@" >"$file"
          }
          gen keys/release.jks iwilldo "CN=IWillDo throwaway, O=test"
          gen keys/other.jks iwilldo "CN=Someone else, O=test"
          gen keys/debug.jks androiddebugkey "CN=Android Debug, O=Android, C=US"
          gen keys/legacy.jks iwilldo "CN=IWillDo throwaway JKS, O=test" JKS keypass1
          keytool -exportcert -keystore keys/other.jks -storepass storepw -alias iwilldo -file other.der
          keytool -importcert -noprompt -keystore keys/release.jks -storepass storepw -alias trusted \
            -file other.der >/dev/null
          good=$(sha keys/release.jks iwilldo)
          other=$(sha keys/other.jks iwilldo)
          legacy=$(sha keys/legacy.jks iwilldo)
          colons=$(printf '%s' "$good" | tr 'a-f' 'A-F' | sed 's/../&:/g; s/:$//')

          # A relative storeFile is the properties file's sibling, wherever
          # the checker runs from.
          props keys/good.properties storeFile=release.jks storePassword=storepw keyAlias=iwilldo keyPassword=storepw
          props keys/absolute.properties "storeFile=$TMPDIR/keys/release.jks" storePassword=storepw keyAlias=iwilldo \
            keyPassword=storepw
          props keys/missing.properties storeFile=release.jks keyAlias=iwilldo
          props keys/nostore.properties storeFile=nope.jks storePassword=storepw keyAlias=iwilldo keyPassword=storepw
          props keys/storepw.properties storeFile=release.jks storePassword=wrong keyAlias=iwilldo keyPassword=storepw
          props keys/alias.properties storeFile=release.jks storePassword=storepw keyAlias=other keyPassword=storepw
          props keys/cert.properties storeFile=release.jks storePassword=storepw keyAlias=trusted keyPassword=storepw
          props keys/keypw.properties storeFile=release.jks storePassword=storepw keyAlias=iwilldo keyPassword=wrong
          props keys/legacy.properties storeFile=legacy.jks storePassword=storepw keyAlias=iwilldo keyPassword=keypass1
          props keys/legacy-keypw.properties storeFile=legacy.jks storePassword=storepw keyAlias=iwilldo \
            keyPassword=storepw
          props keys/debug.properties storeFile=debug.jks storePassword=storepw keyAlias=androiddebugkey \
            keyPassword=storepw

          cases=0
          # accepted <name> <expected stdout> <args...>
          accepted() {
            local name=$1 want=$2 got
            shift 2
            if ! got=$(release-signing "$@" 2>err); then
              echo "FAIL $name: refused:" >&2
              cat err >&2
              exit 1
            fi
            if [ "$got" != "$want" ]; then
              echo "FAIL $name: printed '$got', want '$want'" >&2
              exit 1
            fi
            echo "accepted, as it should be ($name)"
            cases=$((cases + 1))
          }
          # refused <name> <message> <args...>
          refused() {
            local name=$1 message=$2
            shift 2
            if release-signing "$@" >out 2>err; then
              echo "FAIL $name: accepted, printed $(cat out)" >&2
              exit 1
            fi
            if ! grep -qF -- "$message" err; then
              echo "FAIL $name: no '$message' in:" >&2
              cat err >&2
              exit 1
            fi
            echo "refused, as it should be ($name): $(tail -n 1 err)"
            cases=$((cases + 1))
          }

          accepted "relative storeFile, nothing pinned" "$good" keys/good.properties
          accepted "absolute storeFile" "$good" keys/absolute.properties
          accepted "the pin" "$good" keys/good.properties "pin=$good"
          accepted "the pin, upper case with colons" "$good" keys/good.properties "pin=$colons"
          accepted "the pin and an equal extra" "$good" keys/good.properties "pin=$good" "extra=$colons"
          accepted "JKS with its own key password" "$legacy" keys/legacy.properties "pin=$legacy"
          refused "no properties file" "no release signing properties at" keys/absent.properties
          refused "missing keys" "must set storePassword, keyPassword" keys/missing.properties
          refused "no keystore" "keys/nope.jks does not exist" keys/nostore.properties
          refused "wrong storePassword" "cannot open the keystore" keys/storepw.properties
          refused "no such alias" "has no key 'other' (its aliases:" keys/alias.properties
          refused "a certificate entry" "is a certificate, not a private key" keys/cert.properties
          refused "wrong keyPassword" "cannot unlock the key 'iwilldo'" keys/keypw.properties
          refused "wrong keyPassword (JKS)" "cannot unlock the key 'iwilldo'" keys/legacy-keypw.properties
          refused "the Android debug key" "is the Android debug key" keys/debug.properties
          refused "another key than the pin" "but pin pins $other" keys/good.properties "pin=$other"
          refused "an extra that differs from the pin" "but extra pins $other" keys/good.properties "pin=$good" \
            "extra=$other"
          refused "a malformed pin" "pin is not a SHA-256 fingerprint" keys/good.properties "pin=abc"
          echo "android-release-signing: $cases/$cases cases passed"
          touch $out
        '';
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
    android-perf = app "Start and frame times of the release build on the emulator, large dataset (docs/perf.md)" androidPerf;
    android-release = app "Signed release APK and its .sha256 in shells/android/out (IWILLDO_RELEASE_PROPERTIES)" androidRelease;
    android-release-selftest = app "android-release end to end with throwaway keys (part of T2)" androidReleaseSelftest;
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
