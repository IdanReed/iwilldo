# BBS TARGET: nixos-de/modules/home/iwilldo.nix, with the three files beside
# it (iwilldo-api, iwilldo-mcp-headers, iwilldo-tasks/SKILL.md). A
# home-manager module, the successor of ido.nix (PLAN §4, M5 step 3).
# [CONFIRM] the shape against ido.nix on the day: this draft was written from
# what ido.nix installs (ido-api, ido-mcp-headers, the ido-tasks skill, the
# one-time `claude mcp add-json` command) without reading BBS.
#
# Two phases (docs/deploy.md):
#   - review (M5 step 2), optional: import this module NEXT TO ido.nix, with
#     the skill line commented out, so Claude Code keeps using Ido by default
#     and reaches IWillDo only when asked. The token is one minted in
#     IWillDo (Settings → Agent tokens) and stored as sops
#     `iwilldo/mcp-token`. import-wbd at the migration deletes it.
#   - migration (M5 step 3): this module REPLACES ido.nix, skill included,
#     and `iwilldo/mcp-token` takes the value of `ido/mcp-token` (the
#     imported agent token keeps working, hashed, so nothing is re-minted).
#
# The secret itself is declared where ido/mcp-token is today (a NixOS-level
# `sops.secrets."iwilldo/mcp-token"` owned by idan, so it appears at
# /run/secrets/iwilldo/mcp-token). [CONFIRM] that place.
#
# Claude Code keeps MCP servers in ~/.claude.json, which home-manager does
# not own, so the server is registered once by hand (as ido's is):
#   claude mcp add-json --scope user iwilldo \
#     '{"type":"http","url":"https://iwilldo.svc.idanreed.com/api/mcp","headersHelper":"iwilldo-mcp-headers"}'
# (the same JSON as mcp-server.json). At the migration, also:
#   claude mcp remove --scope user ido
# [CONFIRM] the scope ido was added with (`claude mcp get ido`).
{ pkgs, lib, ... }:
let
  # The scripts carry a shebang so they run on their own (tests, a local
  # server); writeShellApplication adds its own, so drop that line.
  script = file: lib.removePrefix "#!/usr/bin/env bash\n" (builtins.readFile file);

  iwilldo-api = pkgs.writeShellApplication {
    name = "iwilldo-api";
    runtimeInputs = [
      pkgs.curl
      pkgs.jq
      pkgs.coreutils
    ];
    text = script ./iwilldo-api;
  };

  iwilldo-mcp-headers = pkgs.writeShellApplication {
    name = "iwilldo-mcp-headers";
    runtimeInputs = [ pkgs.jq ];
    text = script ./iwilldo-mcp-headers;
  };
in
{
  home.packages = [
    iwilldo-api
    iwilldo-mcp-headers
  ];

  # Review phase: comment this out (ido-tasks stays the task skill).
  home.file.".claude/skills/iwilldo-tasks/SKILL.md".source = ./iwilldo-tasks/SKILL.md;
}
