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
      # The text the fixture's user typed (crates/core/tests/ui_fixtures.rs):
      # it is the shell's, so the view model doesn't have it.
      typed() {
        case "$(basename "$1" .json)" in
          app__editing_error) echo " " ;;
          capture__preview) echo "Call mum @tomorrow" ;;
          capture__another_day) echo "Call mum #nowhere" ;;
          capture__where) echo "Fix the shelf" ;;
          mobile__capture) echo "Buy paint @thu !r" ;;
          dialog__capture) echo "Buy paint @fri #home/month !r +stash #nowhere" ;;
        esac
      }
      # shot <name> <fixture> <width> <height> <dark|light>
      shot() {
        text=$(typed "$2")
        iwilldo dev render "$2" ''${text:+--typed "$text"} --width "$3" --height "$4" --format svg --scheme "$5" > "$tmp/shot.svg"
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

  # hm-module.nix under a minimal stand-in for home-manager (home.packages,
  # xdg.configFile) plus, as `wm` says, sway's or niri-flake's options.
  hmEval =
    wm: extra:
    let
      str = lib.mkOption {
        type = lib.types.str;
        default = "Mod4";
      };
      anything = lib.mkOption {
        type = lib.types.anything;
        default = null;
      };
      stub =
        { lib, ... }:
        {
          options = {
            home.packages = lib.mkOption {
              type = lib.types.listOf lib.types.package;
              default = [ ];
            };
            xdg.configFile = lib.mkOption {
              type = lib.types.attrsOf (
                lib.types.submodule { options.source = lib.mkOption { type = lib.types.path; }; }
              );
              default = { };
            };
          }
          // lib.optionalAttrs (wm == "sway") {
            wayland.windowManager.sway.config = {
              modifier = str;
              keybindings = lib.mkOption {
                type = lib.types.attrsOf lib.types.str;
                default = { };
              };
              window.commands = lib.mkOption {
                type = lib.types.listOf lib.types.anything;
                default = [ ];
              };
            };
          }
          // lib.optionalAttrs (wm == "niri") {
            programs.niri.settings = {
              binds = lib.mkOption {
                type = lib.types.attrsOf lib.types.anything;
                default = { };
              };
              window-rules = lib.mkOption {
                type = lib.types.listOf lib.types.anything;
                default = [ ];
              };
              other = anything;
            };
          };
          config._module.args.pkgs = pkgs;
        };
    in
    (lib.evalModules {
      modules = [
        (root + "/hm-module.nix")
        stub
        {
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
          }
          // extra;
        }
      ];
    }).config;

  # A stand-in GUI package (the check needs only its path).
  fakeDesktop = pkgs.writeShellScriptBin "iwilldo-desktop" "exit 0";

  sway = hmEval "sway" { };
  niri = hmEval "niri" {
    desktopPackage = fakeDesktop;
    profile = "work";
  };
  helperOf = c: lib.findFirst (p: (p.name or "") == "iwilldo-quick-add") null c.home.packages;
  swayHelper = helperOf sway;
  niriHelper = helperOf niri;
  swayBind = sway.wayland.windowManager.sway.config.keybindings."Mod4+Shift+a" or "";
  niriBind = niri.programs.niri.settings.binds."Mod+Shift+A".action.spawn or [ ];
  expect =
    what: ok:
    lib.optionalString (!ok) ''
      echo "hm-module: ${what}" >&2
      exit 1
    '';

  hmCheck =
    pkgs.runCommand "tui-hm-module"
      {
        nativeBuildInputs = [ tui ];
      }
      ''
        export HOME=$TMPDIR
        config=${sway.xdg.configFile."iwilldo/config.toml".source}
        iwilldo keys --config "$config" > keys.txt 2> issues.txt
        if [ -s issues.txt ]; then
          cat "$config" issues.txt >&2
          echo "hm-module: the generated config.toml has issues" >&2
          exit 1
        fi
        grep -q '^toggle_done .*q' keys.txt
        grep -q '^open_trash .*g i' keys.txt
        ${expect "no iwilldo-quick-add in home.packages" (swayHelper != null && niriHelper != null)}
        ${expect "the GUI isn't installed" (builtins.elem fakeDesktop niri.home.packages)}
        # Without the GUI: a terminal running `iwilldo add`, floated.
        grep -q 'foot --app-id=iwilldo-quick-add .*/bin/iwilldo add' ${swayHelper}/bin/iwilldo-quick-add
        ${expect "sway: no Mod4+Shift+a binding" (swayBind == "exec ${lib.getExe swayHelper}")}
        ${expect "sway: the window isn't floated" (
          sway.wayland.windowManager.sway.config.window.commands == [
            {
              criteria.app_id = "iwilldo-quick-add";
              command = "floating enable";
            }
          ]
        )}
        grep -q 'bindsym $mod+Shift+a exec ' ${sway.xdg.configFile."iwilldo/quick-add/sway.conf".source}
        # With the GUI: its popup, in the chosen profile.
        grep -q 'iwilldo-desktop --quick-add --profile work' ${niriHelper}/bin/iwilldo-quick-add
        ${expect "niri: no Mod+Shift+A binding" (niriBind == [ (lib.getExe niriHelper) ])}
        grep -q 'Mod+Shift+A { spawn ' ${niri.xdg.configFile."iwilldo/quick-add/niri.kdl".source}
        grep -q 'com.idanreed.iwilldo.quickadd' ${niri.xdg.configFile."iwilldo/quick-add/niri.kdl".source}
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
