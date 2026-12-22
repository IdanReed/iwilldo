# home-manager module: `programs.iwilldo` (PLAN §2, §5 "Configurable keymap,
# layout and theme"). It installs `iwilldo` (the TUI and command line),
# writes ~/.config/iwilldo/config.toml from `settings` (read by the TUI and
# the desktop GUI), and can add `iwilldo-quick-add`, a helper to bind to a
# key in your window manager: it opens a small terminal with the quick-add
# line and its live preview (`iwilldo add` with no text), or runs any other
# capture command you give it (`iwilldo-desktop --quick-add`).
#
#   programs.iwilldo = {
#     enable = true;
#     package = inputs.iwilldo.packages.${pkgs.system}.iwilldo;
#     settings = {
#       keymap."g i" = "open_trash";
#       layout = { sources_width = 28; plan = "today"; };
#       theme.must = "#d14d41";
#       defaults.editor = "nvim";
#     };
#     quickAdd.enable = true;   # then bind `iwilldo-quick-add`, e.g. niri:
#                               #   binds { Mod+A { spawn "iwilldo-quick-add"; } }
#   };
#
# Every setting is documented in docs/tui.md; `iwilldo keys` lists the
# commands a key can be bound to.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.iwilldo;
  toml = pkgs.formats.toml { };
  quickAdd = pkgs.writeShellScriptBin "iwilldo-quick-add" ''
    exec ${cfg.quickAdd.command} "$@"
  '';
in
{
  options.programs.iwilldo = {
    enable = lib.mkEnableOption "IWillDo's TUI and command line (`iwilldo`)";

    package = lib.mkOption {
      type = lib.types.package;
      description = "The `iwilldo` package (the IWillDo flake's `packages.<system>.iwilldo`).";
    };

    settings = lib.mkOption {
      inherit (toml) type;
      default = { };
      example = lib.literalExpression ''
        {
          keymap = { x = "toggle_done"; "g i" = "open_trash"; space = "none"; };
          layout = { sources_width = 28; detail_width = 32; detail = true; plan = "two_weeks"; };
          theme = { must = "#d14d41"; focus = "#334455"; colors.orange = "#e08030"; };
          defaults = { profile = "default"; editor = "nvim"; };
        }
      '';
      description = ''
        `~/.config/iwilldo/config.toml`: `[keymap]` (keys and key sequences
        to commands, `"none"` unbinds), `[layout]`, `[theme]` and
        `[defaults]`. Nothing is written when empty. Unknown or invalid
        settings are reported when `iwilldo` starts.
      '';
    };

    quickAdd = {
      enable = lib.mkEnableOption "`iwilldo-quick-add`, a quick-capture helper to bind to a key";

      terminal = lib.mkOption {
        type = lib.types.str;
        default = "${lib.getExe pkgs.foot} --app-id=iwilldo-quick-add --window-size-chars=80x12";
        defaultText = lib.literalExpression ''"''${lib.getExe pkgs.foot} --app-id=iwilldo-quick-add --window-size-chars=80x12"'';
        description = "A terminal that runs the command after it, for the quick-add window.";
      };

      command = lib.mkOption {
        type = lib.types.str;
        default = "${cfg.quickAdd.terminal} ${lib.getExe cfg.package} add";
        defaultText = lib.literalExpression ''"''${terminal} iwilldo add"'';
        example = "iwilldo-desktop --quick-add";
        description = "What `iwilldo-quick-add` runs (its arguments are appended).";
      };
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ] ++ lib.optional cfg.quickAdd.enable quickAdd;
    xdg.configFile."iwilldo/config.toml" = lib.mkIf (cfg.settings != { }) {
      source = toml.generate "iwilldo-config.toml" cfg.settings;
    };
  };
}
