# IWillDo

IWillDo is a rewrite of Ido (the Will Be Done fork at `~/local/projects/Ido`, live at `ido.svc.idanreed.com`). It is deployed alongside Ido at `iwilldo.svc.idanreed.com`, and the data migrates only after the user's review. It has a Rust/Crux core behind four daily-driver shells (a ratatui TUI, a gpui desktop GUI, Compose, SwiftUI) and an axum sync server that also serves Claude Code's MCP. All of it is built with Nix. **PLAN.md is the source of truth for scope, decisions and milestones. Read it first.** Progress lives in `docs/status.md`, so read that next when resuming.

## Working rules
- This session is the **orchestrator**. It plans, writes contracts and briefs, merges and runs gates. Feature work goes to subagents in their own git worktrees, with disjoint path ownership (PLAN.md §8).
- **Behavioural reference:** the fork `~/local/projects/Ido` @ `251ba447`, for the kept features (PLAN.md §5). The UI is a redesign per §5, not a port. Every intentional divergence from the fork's behaviour goes in `docs/deviations.md`.
- **Plumbing reference:** Idid, `~/local/projects/uhabits-clone`. It uses the same Crux/BoltFFI pins and the same nix, FFI, sync, auth and Android/iOS plumbing. Copy and adapt; don't link across repos.
- **The core owns behaviour, and shells only render ViewModels and perform effects.** That holds in every shell, including the two Rust ones. Shells report gestures; the core decides what a drop means.
- **Four daily drivers.** A feature is done when it works in every column of the PLAN.md §5 matrix.
- **Verification tiers** (PLAN.md §6):
  - T0 `cargo nextest`
  - T1 `nix flake check`
  - T2 `nix run .#verify`
  - T3 `nix run .#verify-e2e`
  - T4 `nix run .#wbd-diff`
  - T5 `nix run .#ux-shots`
  - "Done" means the stated tier is green, reported with the command and pass counts.
- **Tests:**
  - Never weaken, skip or delete a test to get green.
  - Ported fork tests change only with a deviations entry.
  - Screenshot goldens update only together with a viewed diff.
- **Versions:** Crux, BoltFFI, facet, gpui (with gpui_platform and gpui-component, which move together), ratatui and rmcp are pinned exactly (see `docs/adr/`). Upgrade only as a dedicated task.
- **Nix first:** every tool comes from the flake and devshells; there are no global installs. If a tool is missing, add it to the flake.
- **Needs explicit user approval:**
  - git push;
  - anything in `~/local/projects/server/BasicBastardSelfhosted`;
  - publishing images or releases;
  - pulling any live Ido data;
  - anything that deploys.
- **Live systems:** agents never impersonate users or touch Authentik admin, recovery keys or MFA, and never mint or read live tokens.
- **Commits:** conventional commits, with no AI attribution trailers.
- **Agents commit after each logical step,** not only at the end. Usage limits can stop every agent mid-task, and a worktree holding uncommitted work can be lost.
  - To resume a stopped agent, send it a message by its id.
  - If its worktree is gone, start a new agent from the same brief.
