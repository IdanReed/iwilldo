# Track S4: the old-Ido harness (PLAN.md §6 T4, §9 M0). docs/spikes/s4-old-ido.md
# has the details, fixtures/wbd/README.md how fixtures are made.
#
#   nix run .#old-ido -- up                 the pinned fork under Docker, provisioned
#   nix run .#old-ido -- mcp SCRIPT         run an op script, write its transcript
#   nix run .#old-ido -- dump DIR           consistent copy of its SQLite files
#   nix run .#old-ido -- down               remove the container
#   nix run .#old-ido -- fixture SCRIPT DIR all of the above into a fixture directory
#   nix run .#wbd-diff -- --cases N         T4 (crates/wbd-diff; see t4 below)
#   nix run .#wbd-inspect -- DIR            the HyperDB reader over a dump
#   nix run .#wbd-import -- DIR [--archive D] the importer's dry run (docs/migration.md)
#   nix run .#wbd-fixtures -- [CASE...]     regenerate fixtures/wbd/<case> from its script
#
# Docker is the host's daemon; the CLI comes from here. State lives in
# ~/.cache/iwilldo/old-ido/<instance>/, one instance per worktree by default.
{
  pkgs,
  lib,
  root,
  craneLib,
  ...
}@ctx:
let
  rust = import ./rust.nix ctx;
  tools = lib.fileset.toSource {
    root = root + "/tools/old-ido";
    fileset = root + "/tools/old-ido";
  };
  fixtures = lib.fileset.toSource {
    root = root + "/fixtures/wbd";
    fileset = root + "/fixtures/wbd";
  };
  inherit (pkgs) python3;

  old-ido = pkgs.writeShellApplication {
    name = "old-ido";
    runtimeInputs = [
      python3
      pkgs.docker-client
      pkgs.git
    ];
    text = ''
      export PYTHONDONTWRITEBYTECODE=1
      exec python3 ${tools}/old_ido.py "$@"
    '';
  };

  # The HyperDB reader as a binary (crates/migrate), for dumps outside tests.
  wbd-inspect = craneLib.buildPackage (
    rust.commonArgs
    // {
      inherit (rust) cargoArtifacts;
      pname = "wbd-inspect";
      cargoExtraArgs = "-p iwilldo-migrate --bin wbd-inspect";
      doCheck = false;
      meta.mainProgram = "wbd-inspect";
    }
  );

  # The importer's dry run (docs/migration.md): report, normalised
  # ImportData and legacy archive of a dump, writing no IWillDo database.
  wbd-import = craneLib.buildPackage (
    rust.commonArgs
    // {
      inherit (rust) cargoArtifacts;
      pname = "wbd-import";
      cargoExtraArgs = "-p iwilldo-migrate --bin wbd-import";
      doCheck = false;
      meta.mainProgram = "wbd-import";
    }
  );

  # Regenerates fixtures/wbd/<case> from tools/old-ido/scripts/<case>.json
  # in the current checkout (every case, or the ones named), each on its
  # own throwaway container. The importer goldens then need
  # `UPDATE_GOLDENS=1 cargo nextest run -p iwilldo-migrate` and a reviewed
  # diff (docs/migration.md §Goldens).
  wbd-fixtures = pkgs.writeShellApplication {
    name = "wbd-fixtures";
    runtimeInputs = [
      old-ido
      wbd-inspect
      pkgs.coreutils
      pkgs.git
    ];
    text = ''
      top=$(git rev-parse --show-toplevel)
      cd "$top"
      cases=("$@")
      if [ "''${#cases[@]}" -eq 0 ]; then
        for s in tools/old-ido/scripts/*.json; do
          cases+=("$(basename "$s" .json)")
        done
      fi
      for case in "''${cases[@]}"; do
        script="tools/old-ido/scripts/$case.json"
        if [ ! -f "$script" ]; then
          echo "wbd-fixtures: no script $script" >&2
          exit 2
        fi
        echo "::: wbd-fixtures: $case"
        old-ido --instance "fixtures-$case-$$" fixture "$script" "fixtures/wbd/$case"
        wbd-inspect "fixtures/wbd/$case" >/dev/null
        echo "  the reader decodes fixtures/wbd/$case"
      done
      echo "::: wbd-fixtures: ''${#cases[@]} cases regenerated; now run UPDATE_GOLDENS=1 cargo nextest run -p iwilldo-migrate and review the diff"
    '';
  };

  # T4's runner (crates/wbd-diff): generated op scripts against the fork and
  # IWillDo, normalised answers diffed, failures minimised into
  # fixtures/wbd-diff (replayed by T1's rust-tests).
  wbd-diff-runner = craneLib.buildPackage (
    rust.commonArgs
    // {
      inherit (rust) cargoArtifacts;
      pname = "wbd-diff";
      cargoExtraArgs = "-p iwilldo-wbd-diff --bin wbd-diff";
      doCheck = false;
      meta.mainProgram = "wbd-diff";
    }
  );

  # T4 (`nix run .#wbd-diff -- --cases N [--seed S] [--jobs J]`):
  # 1. the harness still answers as when fixtures/wbd/m0-first was recorded
  #    (tools/list and the scripted session), so the image hasn't drifted;
  # 2. wbd-diff runs N generated cases against that container and IWillDo
  #    (the real server in process, over a fresh store), writing any
  #    minimised failure to fixtures/wbd-diff in the current checkout
  #    (IWILLDO_WBD_DIFF_FIXTURES overrides), and keeps each case's closing
  #    reads;
  # 3. the reader decodes the container's dump, and the migration round
  #    trip: the dump imported as `iwilldo-server import-wbd` does answers
  #    those reads as the fork did.
  t4 = pkgs.writeShellApplication {
    name = "wbd-diff-t4";
    runtimeInputs = [
      old-ido
      wbd-inspect
      wbd-diff-runner
      pkgs.coreutils
      pkgs.git
    ];
    text = ''
      fixture=${fixtures}/m0-first
      script=${tools}/scripts/m0-first.json
      top=$(git rev-parse --show-toplevel 2>/dev/null || pwd)
      out=''${IWILLDO_WBD_DIFF_FIXTURES:-$top/fixtures/wbd-diff}
      work=$(mktemp -d "''${TMPDIR:-/tmp}/iwilldo-wbd-t4.XXXXXX")
      instance="t4-$$"
      run() { old-ido --instance "$instance" --state-dir "$work/state" "$@"; }
      cleanup() {
        run down >/dev/null 2>&1 || true
        rm -rf "$work"
      }
      trap cleanup EXIT

      run up
      run tools-list --out "$work/tools-list.json"
      run compare "$fixture/tools-list.json" "$work/tools-list.json"
      run mcp "$script" --out "$work/mcp.json"
      run compare "$fixture/mcp.json" "$work/mcp.json"
      wbd-diff --fork-state "$work/state/state.json" --fixtures "$out" \
        --round-trip-record "$work/reads.json" "$@"
      run dump "$work/dump" --leave-stopped
      wbd-inspect "$work/dump" >/dev/null
      echo "::: wbd-diff-t4: the reader decodes the dump"
      wbd-diff --round-trip "$work/dump" "$work/reads.json"
    '';
  };

  # T1: the harness lints, its offline self-test passes, every op script
  # validates, and the committed transcripts still parse and normalise.
  contract =
    pkgs.runCommand "old-ido-contract"
      {
        nativeBuildInputs = [
          python3
          pkgs.ruff
        ];
      }
      ''
        export PYTHONDONTWRITEBYTECODE=1
        cd ${tools}
        ruff check --no-cache .
        ruff format --no-cache --check .
        python3 old_ido.py selftest
        python3 old_ido.py validate scripts/*.json
        for case in ${fixtures}/*/; do
          python3 old_ido.py compare "$case/mcp.json" "$case/mcp.json"
          python3 old_ido.py compare "$case/tools-list.json" "$case/tools-list.json"
        done
        touch $out
      '';

  app = drv: {
    type = "app";
    program = lib.getExe drv;
  };
in
{
  packages = {
    inherit
      old-ido
      wbd-inspect
      wbd-import
      wbd-fixtures
      wbd-diff-runner
      ;
  };

  checks = {
    old-ido-contract = contract;
  };

  apps = {
    old-ido = app old-ido;
    wbd-inspect = app wbd-inspect;
    wbd-import = app wbd-import;
    wbd-fixtures = app wbd-fixtures;
    wbd-diff-runner = app wbd-diff-runner;
  };

  shellPackages = [ old-ido ];

  verify.t4 = t4;
}
