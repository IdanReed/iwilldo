# Rules for every track agent

You are a track agent working for the IWillDo orchestrator, in your own git worktree. Read `CLAUDE.md`, then `PLAN.md` (the source of truth), then your brief in this directory. This file applies to every brief.

## Paths

- Your brief lists the paths you **own**. Edit only those. Everything else is read-only for you, in particular `crates/core` (the contract), `flake.nix`, `nix/rust.nix`, `nix/verify.nix`, `Cargo.toml` (workspace root: `members = ["crates/*"]` already picks up new crates), `docs/status.md` and other tracks' paths.
- `flake.nix` already imports `nix/{android,ios,desktop,server,wbd}.nix` **if the file exists**, so a track adds its module by creating its file. Return `{ packages, checks, apps, devShells, shellPackages, verify }` (all optional) as in Idid; `verify.t2`/`t3`/`t4`/`t5` are `writeShellApplication` scripts that print their pass counts and exit non-zero on failure.
- `nix/rust.nix` builds the whole workspace in one crane derivation (T1: clippy `-D warnings`, rustfmt, nextest). Its fileset includes `*.rs`, `Cargo.toml`s, `fixtures/`, and `*.sql`, `*.snap`, `*.json`, `*.toml`, `*.md` under `crates/`. If your crate needs another file type or a native library in that derivation, **say so in your report** (or, if blocking, make the minimal edit to `nix/rust.nix` in its own commit and flag it: the orchestrator reviews it at merge).
- If you need the contract (`crates/core`) to change, don't edit it: work around it in your own code if you can, and put the exact change you need in your report.

## References

- **Plumbing: Idid**, `~/local/projects/uhabits-clone` (read-only). Same Crux/BoltFFI pins and the same nix, FFI, sync, auth, Android and iOS plumbing. **Copy and adapt; never link or path-depend across repos.** Its `docs/` (ADRs, `docs/spikes/s2-android.md`, `s3-ios.md`, `docs/core.md`, `docs/android.md`, `docs/ios.md`) record the gotchas it already solved. Rename everything: `habits`/`idid`/`tandem` → `iwilldo`, app id `com.idanreed.iwilldo`, env vars `IWILLDO_*`, caches `~/.cache/iwilldo/`.
- **Behaviour: the Ido fork**, `~/local/projects/Ido` @ `251ba447` (read-only; `apps/slices`, `apps/api`). Don't modify it, don't run its package manager in place (copy what you need into your scratch space if you must build it).

## Toolchain

- **Nix first.** Every tool comes from the flake (`nix develop`, `nix develop .#android`, …). No global installs; if a tool is missing, add it to your nix module.
- **Flakes only see git-tracked files**: `git add` new files before `nix build`/`nix flake check`/`nix run`.
- Use your own worktree's `target/` (the default). Don't share build dirs with other worktrees or with Idid.
- Keep scratch files in your own subdirectory of the scratchpad (other agents share it).
- The machine has 16 cores and ~60 GB RAM shared with up to four other agents. Don't run more than one `nix flake check` at a time in your worktree.

## Tests

- Verification tiers (PLAN §6): T0 `cargo nextest run -p <crate>` + `cargo clippy --all-targets -- -D warnings` + `cargo fmt --check`; T1 `nix flake check -L`; T2 `nix run .#verify`; T3 `nix run .#verify-e2e`.
- **Never weaken, skip, ignore or delete a test to get green.** If a test can't pass for a reason outside your paths, stop and report it.
- Ported fork tests change only with a `docs/deviations.md` entry (propose the entry in your report; the orchestrator owns that file unless your brief gives it to you).
- Screenshot goldens update only together with a viewed diff.

## Git

- **Commit after each logical step**, not only at the end: usage limits can stop you mid-task, and uncommitted work in a worktree can be lost. Conventional commits (`feat(tui): …`, `build(android): …`), **no AI attribution trailers**, no `Co-Authored-By`.
- Never push, never create remotes or tags.
- **Never work in another agent's worktree**, and never merge another track's branch into your own. To test against another track's unmerged work, make a throwaway worktree on a temporary branch (`git worktree add <your scratch dir>/int -b tmp-<you>-int`), merge there, and delete it afterwards. Your track branch carries only your commits (plus `main`, by rebase).
- Before reporting done: rebase on the current `main` (`git rebase main`; main is the repo's `main` branch, shared by all worktrees), re-run your brief's verify command, and make sure your worktree is clean.

## Live systems and safety

- Never touch `ido.svc.idanreed.com`, `iwilldo.svc.idanreed.com`, Authentik, `~/local/projects/server/BasicBastardSelfhosted`, or any live data. Never impersonate users, never mint or read live tokens. Local Docker containers you start yourself are fine; stop them when done.
- Don't publish anything (images, releases, packages).

## Report (your final message)

1. **What changed**: commits (hash + subject) and the paths touched.
2. **Evidence**: the exact verify command(s) from your brief and their pass counts (paste the summary lines).
3. **Known gaps**: anything in the definition of done that isn't fully met, and why.
4. **Contract requests**: changes you need in `crates/core`, `nix/rust.nix`, `flake.nix` or another track's paths.
5. **Deviations**: proposed `docs/deviations.md` entries.
6. **Gotchas** worth recording for later tracks.
