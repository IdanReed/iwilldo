# Track: server (M2 B2). The iwilldo-server binary, its OCI image, dev-oidc,
# an end-to-end smoke check of the release binaries, and a local dev stack.
# docs/server.md has the details.
#
#   packages.iwilldo-server   the server and its admin CLI
#   packages.dev-oidc         the test OIDC issuer (Authentik-shaped)
#   packages.server-image     ghcr.io/idanreed/iwilldo-server:<version>
#                             (built by `nix flake check`; never pushed from here)
#   nix run .#server-dev      dev-oidc + the server on loopback, with a token
{
  pkgs,
  lib,
  craneLib,
  ...
}@ctx:
let
  rust = import ./rust.nix ctx;
  version = "0.1.0";

  iwilldo-server = craneLib.buildPackage (
    rust.commonArgs
    // {
      inherit (rust) cargoArtifacts;
      inherit version;
      pname = "iwilldo-server";
      cargoExtraArgs = "--locked -p iwilldo-server --bin iwilldo-server";
      # The tests run in nix/rust.nix (checks.rust-tests).
      doCheck = false;
      meta.mainProgram = "iwilldo-server";
    }
  );

  dev-oidc = craneLib.buildPackage (
    rust.commonArgs
    // {
      inherit (rust) cargoArtifacts;
      inherit version;
      pname = "iwilldo-dev-oidc";
      cargoExtraArgs = "--locked -p iwilldo-dev-oidc --bin dev-oidc";
      doCheck = false;
      meta.mainProgram = "dev-oidc";
    }
  );

  server = lib.getExe iwilldo-server;

  # No shell, no curl: the healthcheck is the binary's own subcommand. TLS
  # roots (webpki) and the tz database (chrono-tz) are compiled in.
  server-image = pkgs.dockerTools.buildLayeredImage {
    name = "ghcr.io/idanreed/iwilldo-server";
    tag = version;
    # On PATH as /bin/iwilldo-server, so the compose healthcheck can name it.
    # Admin commands pass their arguments to the entrypoint:
    # `docker compose run --rm iwilldo agent list --user <id>`.
    contents = [ iwilldo-server ];
    # /data holds every user's data: owner-only (review S1 #6).
    fakeRootCommands = ''
      mkdir -p data tmp
      chmod 1777 tmp
      chown 1000:1000 data
      chmod 700 data
    '';
    config = {
      Entrypoint = [ server ];
      User = "1000:1000";
      WorkingDir = "/data";
      Env = [
        "PATH=/bin"
        "IWILLDO_DATA_DIR=/data"
        "IWILLDO_LISTEN=0.0.0.0:8080"
      ];
      ExposedPorts."8080/tcp" = { };
      Volumes."/data" = { };
      Healthcheck = {
        Test = [
          "CMD"
          server
          "healthcheck"
        ];
        Interval = 30 * 1000000000;
        Timeout = 5 * 1000000000;
        StartPeriod = 10 * 1000000000;
        Retries = 3;
      };
      Labels = {
        "org.opencontainers.image.title" = "iwilldo-server";
        "org.opencontainers.image.description" =
          "IWillDo, a rewrite of Ido: sync server, management API, MCP and REST for Claude Code";
        # Links the GHCR package to its repository.
        "org.opencontainers.image.source" = "https://github.com/IdanReed/iwilldo";
        "org.opencontainers.image.version" = version;
        "org.opencontainers.image.licenses" = "AGPL-3.0-or-later";
      };
    };
  };

  # The image's /data is owner-only and belongs to the server's user
  # (review S1 #6).
  server-image-data =
    pkgs.runCommand "server-image-data"
      {
        nativeBuildInputs = [
          pkgs.gnutar
          pkgs.gzip
          pkgs.jq
          pkgs.gnugrep
        ];
      }
      ''
        mkdir img
        tar -xzf ${server-image} -C img
        found=0
        for layer in $(jq -r '.[0].Layers[]' img/manifest.json); do
          if entry=$(tar -tvf "img/$layer" | grep -E ' \./data/$'); then
            echo "$entry"
            case "$entry" in
              "drwx------ 1000/1000 "*) found=1 ;;
              *)
                echo "/data is not 0700 and 1000:1000"
                exit 1
                ;;
            esac
          fi
        done
        test "$found" = 1
        touch $out
      '';

  # The release binaries end to end: dev-oidc issues, the server verifies,
  # a space is created with its inbox, a sync pulls it, an agent token is
  # minted and refused on the user-only routes, the healthcheck subcommand
  # answers, the admin CLI works on the stopped server's database
  # (loopback works in the sandbox).
  server-smoke =
    pkgs.runCommand "server-smoke"
      {
        nativeBuildInputs = [
          iwilldo-server
          dev-oidc
          pkgs.curl
          pkgs.gnugrep
        ];
      }
      ''
        export HOME=$TMPDIR
        issuer=http://127.0.0.1:18413/application/o/iwilldo/
        dev-oidc serve --listen 127.0.0.1:18413 --key $TMPDIR/key.json --quiet &
        oidc=$!
        export IWILLDO_DATA_DIR=$TMPDIR/data
        IWILLDO_LISTEN=127.0.0.1:18412 IWILLDO_OIDC_ISSUER=$issuer \
          IWILLDO_OIDC_AUDIENCE=iwilldo IWILLDO_TZ=Asia/Jerusalem iwilldo-server serve &
        srv=$!
        for _ in $(seq 100); do
          iwilldo-server healthcheck 127.0.0.1:18412 2>/dev/null && break
          sleep 0.1
        done
        iwilldo-server healthcheck 127.0.0.1:18412
        test "$(curl -fsS http://127.0.0.1:18412/api/health)" = '{"ok":true}'
        for _ in $(seq 100); do
          test -f $TMPDIR/key.json && break
          sleep 0.1
        done
        token=$(dev-oidc mint --key $TMPDIR/key.json --issuer $issuer --sub alice --email alice@example.com)
        api() {
          curl -sS -o $TMPDIR/body -w '%{http_code}' -H "Authorization: Bearer $1" \
            -H 'Content-Type: application/json' "''${@:2}"
        }
        test "$(api "$token" -d '{"name":"Home"}' http://127.0.0.1:18412/api/v1/spaces)" = 201
        cat $TMPDIR/body
        test "$(api "$token" -d '{"api_version":1,"node":1,"spaces":[]}' http://127.0.0.1:18412/api/v1/sync)" = 200
        grep -q '"name":"Home"' $TMPDIR/body
        grep -q '"title":"Inbox"' $TMPDIR/body
        test "$(api "$token" -d '{"name":"Claude"}' http://127.0.0.1:18412/api/v1/agents)" = 201
        agent=$(grep -o '"token":"[^"]*"' $TMPDIR/body | cut -d'"' -f4)
        test "$(api "$agent" -d '{"api_version":1,"node":1,"spaces":[]}' http://127.0.0.1:18412/api/v1/sync)" = 401
        test "$(curl -s -o /dev/null -w '%{http_code}' -X POST http://127.0.0.1:18412/api/v1/sync)" = 401
        test "$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18412/nope)" = 404
        user=$(api "$token" http://127.0.0.1:18412/api/v1/me >/dev/null; grep -o '"user":"[^"]*"' $TMPDIR/body | cut -d'"' -f4)
        # Owner-only data at rest (review S1 #6).
        test "$(stat -c %a $IWILLDO_DATA_DIR)" = 700
        for f in $IWILLDO_DATA_DIR/iwilldo.db*; do
          test "$(stat -c %a "$f")" = 600
        done
        kill -TERM $srv
        wait $srv
        iwilldo-server agent list --user "$user" | grep -q Claude
        iwilldo-server rotate-server-id
        iwilldo-server reset-dataset | grep -q 'dataset id'
        iwilldo-server --version
        kill $oidc
        touch $out
      '';

  server-dev = pkgs.writeShellApplication {
    name = "server-dev";
    runtimeInputs = [
      iwilldo-server
      dev-oidc
      pkgs.coreutils
      pkgs.curl
    ];
    text = ''
      port="''${IWILLDO_DEV_PORT:-10312}"
      oidc_port="''${IWILLDO_DEV_OIDC_PORT:-10313}"
      dir="$(mktemp -d -t iwilldo-server-dev.XXXXXX)"
      cleanup() {
        for pid in $(jobs -p); do kill "$pid" 2>/dev/null || true; done
        wait 2>/dev/null || true
        rm -rf "$dir"
      }
      trap cleanup EXIT INT TERM

      issuer="http://127.0.0.1:$oidc_port/application/o/iwilldo/"
      dev-oidc serve --listen "127.0.0.1:$oidc_port" --key "$dir/oidc-key.json" &
      for _ in $(seq 100); do
        curl -fsS "''${issuer}.well-known/openid-configuration" >/dev/null 2>&1 && break
        sleep 0.1
      done

      IWILLDO_DATA_DIR="$dir/data" IWILLDO_LISTEN="127.0.0.1:$port" \
        IWILLDO_OIDC_ISSUER="$issuer" IWILLDO_OIDC_AUDIENCE=iwilldo \
        IWILLDO_TZ="''${IWILLDO_TZ:-UTC}" RUST_LOG="''${RUST_LOG:-info}" iwilldo-server serve &
      for _ in $(seq 100); do
        iwilldo-server healthcheck "127.0.0.1:$port" 2>/dev/null && break
        sleep 0.1
      done
      iwilldo-server healthcheck "127.0.0.1:$port"

      token="$(dev-oidc mint --key "$dir/oidc-key.json" --issuer "$issuer" \
        --sub alice --email alice@example.com)"
      cat <<EOF

      iwilldo-server dev stack (Ctrl-C stops it and deletes $dir)
        server   http://127.0.0.1:$port   (data $dir/data)
        issuer   $issuer   (client id iwilldo; the desktop loopback redirect is allowed)
        token    for alice, valid 1 hour (more: dev-oidc mint --key $dir/oidc-key.json --issuer $issuer --sub bob)

      Create a space, then pull everything:
        curl -sS http://127.0.0.1:$port/api/v1/spaces -H 'Authorization: Bearer $token' \\
          -H 'Content-Type: application/json' -d '{"name":"Home"}'
        curl -sS http://127.0.0.1:$port/api/v1/sync -H 'Authorization: Bearer $token' \\
          -H 'Content-Type: application/json' -d '{"api_version":1,"node":1,"spaces":[]}'

      An agent token for MCP and the REST subset:
        curl -sS http://127.0.0.1:$port/api/v1/agents -H 'Authorization: Bearer $token' \\
          -H 'Content-Type: application/json' -d '{"name":"Claude"}'

      EOF
      wait
    '';
  };
in
{
  packages = {
    inherit iwilldo-server dev-oidc server-image;
  };
  checks = {
    inherit server-image server-image-data server-smoke;
  };
  apps.server-dev = {
    type = "app";
    program = lib.getExe server-dev;
  };
}
