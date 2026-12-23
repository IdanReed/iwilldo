# Track: performance (M4). `nix run .#bench [-- <filter>]` runs the scenarios
# of docs/perf.md in this checkout (release build) and prints them as a
# table: about a minute after the build. The machine's load is beside each
# number. Not a check: timings on a busy machine prove nothing. T1 has the
# guards (crates/bench/tests/guards.rs), which count work instead.
{
  pkgs,
  lib,
  ...
}@ctx:
let
  rust = import ./rust.nix ctx;

  bench = pkgs.writeShellApplication {
    name = "bench";
    runtimeInputs = [
      pkgs.git
      pkgs.stdenv.cc
    ]
    ++ rust.commonArgs.nativeBuildInputs
    ++ rust.shellPackages;
    text = ''
      cd "$(git rev-parse --show-toplevel)"
      export LD_LIBRARY_PATH=${rust.commonArgs.LD_LIBRARY_PATH}
      echo "commit $(git rev-parse --short HEAD), $(uname -srm)"
      sed -n 's/^model name[^:]*: //p' /proc/cpuinfo | head -n 1
      exec cargo bench -p iwilldo-bench --bench perf -- "$@"
    '';
  };
in
{
  apps.bench = {
    type = "app";
    program = lib.getExe bench;
    meta.description = "Time the core, the TUI and the server on the large dataset (docs/perf.md)";
  };
}
