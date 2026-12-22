# Track: TUI (M3 C1). The `iwilldo` package (TUI + CLI) is built by
# nix/desktop.nix together with the GUI; this module adds:
#   nix run .#tui-shots      every view model in fixtures/viewmodels drawn by
#                            the real TUI (`iwilldo dev render`) as PNGs, on a
#                            dark and a light terminal palette at 160x45, plus
#                            a few at 80x30 (one pane at a time), under
#                            $UX_SHOTS_DIR/tui (default target/ux-shots/tui)
#   checks.tui-hm-module     hm-module.nix evaluated with a stub home-manager:
#                            the config.toml it writes loads with no issues
#                            (`iwilldo keys`), and the quick-add helper exists
#   verify.t5                tui-shots (T5, `nix run .#ux-shots`)
# Guide: docs/tui.md.
{
  pkgs,
  lib,
  craneLib,
  root,
  ...
}@ctx:
let
  rust = import ./rust.nix ctx;

  # The `iwilldo` binary alone (the shots and the module check need no GUI).
  tui = craneLib.buildPackage (
    rust.commonArgs
    // {
      inherit (rust) cargoArtifacts;
      pname = "iwilldo-tui";
      cargoExtraArgs = "--locked -p iwilldo-tui --bin iwilldo";
      doCheck = false;
      meta.mainProgram = "iwilldo";
    }
  );

  fixtures = lib.fileset.toSource {
    inherit root;
    fileset = root + "/fixtures/viewmodels";
  };

  # Pinned fonts, so the images don't depend on the machine: DejaVu Sans
  # Mono for the cells, Noto Color Emoji for project icons.
  fontDirs = [
    "${pkgs.dejavu_fonts}/share/fonts"
    "${pkgs.noto-fonts-color-emoji}/share/fonts"
  ];
  resvgFonts = lib.concatMapStringsSep " " (d: "--use-fonts-dir ${d}") fontDirs;

  # Narrow terminals: one pane at a time.
  narrow = [
    "app__loaded"
    "app__project"
    "app__detail_task"
    "overlay__settings"
    "dialog__rule"
  ];

  shots = pkgs.writeShellApplication {
    name = "tui-shots";
    runtimeInputs = [
      tui
      pkgs.resvg
      pkgs.coreutils
    ];
    text = ''
      out="''${UX_SHOTS_DIR:-target/ux-shots}/tui"
      mkdir -p "$out"
      rm -f "$out"/*.png
      tmp=$(mktemp -d -t iwilldo-tui-shots.XXXXXX)
      trap 'rm -rf "$tmp"' EXIT
      count=0
      # shot <name> <fixture> <width> <height> <dark|light>
      shot() {
        iwilldo dev render "$2" --width "$3" --height "$4" --format svg --scheme "$5" > "$tmp/shot.svg"
        if ! resvg --skip-system-fonts ${resvgFonts} "$tmp/shot.svg" "$out/$1-$5.png" 2> "$tmp/resvg.log"; then
          cat "$tmp/resvg.log" >&2
          echo "tui-shots: $1 ($5) failed" >&2
          exit 1
        fi
        count=$((count + 1))
      }
      for f in ${fixtures}/fixtures/viewmodels/*.json; do
        name=$(basename "$f" .json)
        shot "$name" "$f" 160 45 dark
        shot "$name" "$f" 160 45 light
      done
      for name in ${lib.concatStringsSep " " narrow}; do
        shot "narrow__$name" "${fixtures}/fixtures/viewmodels/$name.json" 80 30 dark
      done
      echo "tui-shots: $count images in $out (160x45 dark and light per fixture, 80x30 narrow)"
    '';
  };

  # hm-module.nix under a minimal stand-in for home-manager's options.
  hm = lib.evalModules {
    modules = [
      (root + "/hm-module.nix")
      (
        { lib, ... }:
        {
          options.home.packages = lib.mkOption {
            type = lib.types.listOf lib.types.package;
            default = [ ];
          };
          options.xdg.configFile = lib.mkOption {
            type = lib.types.attrsOf (
              lib.types.submodule {
                options.source = lib.mkOption { type = lib.types.path; };
              }
            );
            default = { };
          };
          config = {
            _module.args.pkgs = pkgs;
            programs.iwilldo = {
              enable = true;
              package = tui;
              settings = {
                keymap = {
                  q = "toggle_done";
                  "g i" = "open_trash";
                };
                layout = {
                  sources_width = 28;
                  plan = "today";
                };
                theme = {
                  must = "#d14d41";
                  colors.orange = "#e08030";
                };
                defaults.editor = "nvim";
              };
              quickAdd.enable = true;
            };
          };
        }
      )
    ];
  };
  hmConfig = hm.config.xdg.configFile."iwilldo/config.toml".source;
  hmNames = map (p: p.name or "") hm.config.home.packages;

  hmCheck =
    pkgs.runCommand "tui-hm-module"
      {
        nativeBuildInputs = [ tui ];
      }
      ''
        export HOME=$TMPDIR
        iwilldo keys --config ${hmConfig} > keys.txt 2> issues.txt
        if [ -s issues.txt ]; then
          cat ${hmConfig} issues.txt >&2
          echo "hm-module: the generated config.toml has issues" >&2
          exit 1
        fi
        grep -q '^toggle_done .*q' keys.txt
        grep -q '^open_trash .*g i' keys.txt
        ${lib.optionalString (!(builtins.elem "iwilldo-quick-add" hmNames)) ''
          echo "hm-module: no iwilldo-quick-add in home.packages" >&2
          exit 1
        ''}
        touch $out
      '';

  app = drv: {
    type = "app";
    program = lib.getExe drv;
  };
in
{
  apps.tui-shots = app shots;
  checks.tui-hm-module = hmCheck;
  verify.t5 = shots;
}
