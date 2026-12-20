# Verification entry points (PLAN.md §6). Tracks plug in by returning
#   verify = { t2 = <script drv>; t3 = <script drv>; t4 = ...; t5 = ...; }
# from their nix/<track>.nix. Each step is a script that exits non-zero on
# failure and prints its own pass counts.
{
  pkgs,
  lib,
  modules,
  ...
}:
let
  steps =
    tier: lib.concatMap (m: lib.optional ((m.verify or { }) ? ${tier}) m.verify.${tier}) modules;
  runner =
    name: tier: preamble:
    pkgs.writeShellApplication {
      inherit name;
      runtimeInputs = [ pkgs.nix ];
      text = ''
        set -euo pipefail
        ${preamble}
        ${lib.concatMapStringsSep "\n" (s: ''
          echo "::: ${s.name}"
          ${lib.getExe s} "$@"
        '') (steps tier)}
        echo "::: ${name}: ${toString (builtins.length (steps tier))} steps passed"
      '';
    };
  app = drv: {
    type = "app";
    program = lib.getExe drv;
  };
in
{
  apps = {
    # T2: T1 plus non-hermetic suites (Gradle, gpui interaction + screenshots, Swift on Linux).
    verify = app (
      runner "verify" "t2" ''
        echo "::: nix flake check"
        nix flake check -L
      ''
    );
    # T3: emulator + multi-device e2e. Run after T2.
    verify-e2e = app (runner "verify-e2e" "t3" "");
    # T4: the old Ido server vs ours (`nix run .#wbd-diff -- --cases N`).
    wbd-diff = app (runner "wbd-diff" "t4" "");
    # T5: screenshot sets for the UX reviewer.
    ux-shots = app (runner "ux-shots" "t5" "");
  };
}
