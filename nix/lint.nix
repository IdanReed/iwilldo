# Nix hygiene checks (tier T1).
{ pkgs, root, ... }:
let
  nixFiles = pkgs.lib.fileset.toSource {
    inherit root;
    fileset = pkgs.lib.fileset.fileFilter (f: f.hasExt "nix") root;
  };
  check =
    name: cmd:
    pkgs.runCommand name
      {
        nativeBuildInputs = [
          pkgs.nixfmt
          pkgs.statix
          pkgs.deadnix
        ];
      }
      ''
        cd ${nixFiles}
        ${cmd}
        touch $out
      '';
in
{
  checks = {
    nix-fmt = check "nix-fmt" "nixfmt --check $(find . -name '*.nix')";
    nix-statix = check "nix-statix" "statix check .";
    nix-deadnix = check "nix-deadnix" "deadnix --fail .";
  };
  shellPackages = [
    pkgs.nixfmt
    pkgs.statix
    pkgs.deadnix
  ];
}
