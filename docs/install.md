# Installing IWillDo

How each person gets IWillDo onto each device, signs in and shares a space (PLAN §9 M5 step 1, "Install walkthrough"). The server side is `docs/deploy.md`; this file assumes the server and its Authentik application are live. Idan uses Android and the desktop; the partner uses an iPhone. Every client is a full daily driver (PLAN §5), works offline, and syncs when it can reach the server.

Values marked **[CONFIRM]** are decided at M5 (`docs/deploy.md` lists them all). Publishing a release or changing BBS is an **[APPROVAL]** step of `docs/deploy.md`, not of this guide.

## Before anything: an account and the tailnet

Every device needs two things:

1. **An Authentik account in the group `iwilldo-users`.**
   - Idan's membership is declared in BBS (`headscale-oidc.yaml`).
   - The partner is added once, by hand: see [Adding the partner](#adding-the-partner). Anyone outside the group is refused at the Authentik sign-in page and never gets a token.
2. **Tailscale joined to the Headscale tailnet**, to sync. `iwilldo.svc.idanreed.com` answers only on the tailnet.
   - Signing in works anywhere, because `auth.idanreed.com` is public. Off the tailnet, the apps keep working offline and sync once Tailscale is back: the sync status says how many changes are waiting.
   - Tailscale app → Settings → Accounts → **Use an alternate server** → the Headscale login server URL ([CONFIRM] the URL; it is the same one Idid's setup uses). Both phones are already on the tailnet if Idid is installed.

To check from a device on the tailnet, open `https://iwilldo.svc.idanreed.com/api/health` in a browser: it should answer `{"ok":true}`.

## Android (Obtainium)

The signed APK is attached to each GitHub release `android-v<version>` of `IdanReed/iwilldo` ([CONFIRM] the repo is public; otherwise Obtainium needs a GitHub token). [Obtainium](https://github.com/ImranR98/Obtainium) installs it and keeps it updated.

1. Install Obtainium (from its GitHub releases or F-Droid).
2. In Obtainium, **Add App**:
   - **App source URL**: `https://github.com/IdanReed/iwilldo`. Obtainium recognises GitHub and reads its releases.
   - **Filter APKs by regular expression**: `iwilldo-.*\.apk`. Each release also carries a `.sha256` file, which this filter skips.
   - Then **Install**. Android asks once to allow installs from Obtainium.
3. **First install only: check the signing certificate.** Compare the APK's certificate with the release key's SHA-256 fingerprint, using [AppVerifier](https://github.com/soupslurpr/AppVerifier) on the phone or `apksigner verify --print-certs iwilldo-<version>.apk` (in `nix develop .#android`). The expected fingerprint is [CONFIRM] (`docs/deploy.md` "Android releases": it exists once the release key does). From then on, Android itself refuses any update signed by another key.
4. Open **IWillDo** → **Sign in**. Authentik opens in a browser tab; sign in, and the tab hands the code back to the app (redirect `com.idanreed.iwilldo:/oauth2redirect`). The first sync then pulls your spaces.
5. Optional extras:
   - **The Today widget**: long-press the home screen → Widgets → IWillDo → Today. Its checkboxes toggle tasks, and its **+** opens quick add.
   - **Quick Settings tile** "Add task": pull down Quick Settings → edit (pencil) → drag the tile in.
   - **Share to IWillDo**: share text or a link from any app; it becomes one task, parsed with the capture syntax (`title @tomorrow #project !r +stash`), in the Inbox unless the text names a project.
   - **Background sync** runs every 15 minutes when online. Live updates from the other person arrive while the app is open.

**Updates:** Obtainium checks the releases and offers each new version. A release must have a higher `versionCode`, and Android installs it over the old one with the data kept.

## iPhone (SideStore)

**Blocked until the Xcode 27.1 SDK is installed** on the Linux machine (PLAN §11.2): there is no `.ipa` before that. The app is sideloaded with **SideStore** under a free Apple ID, exactly as Idid is. Idid's `docs/install-ios.md` is the long walkthrough; `docs/ios.md` "Installing" has the IWillDo differences. In short:

1. **On Linux, once** (idan): `services.usbmuxd.enable = true;` in NixOS. Install the SDK (`nix run .#ios-sdk-status` prints the steps; one SDK serves Idid and IWillDo). Then:

   ```sh
   nix run .#ios-build          # → shells/ios/out/IWillDo.ipa (unsigned)
   ```

2. **On the iPhone, once**: LocalDevVPN from the App Store, then SideStore through `nix develop .#ios -c iloader` (USB, Trust), trust the developer profile, turn on Developer Mode, and sign in to SideStore with the same Apple ID. **Already done if Idid is installed.**
3. **Install IWillDo**:
   1. Put `IWillDo.ipa` in the phone's Files app, for example served from Linux and downloaded in Safari:

      ```sh
      nix shell nixpkgs#python3 -c python3 -m http.server 8000 --directory shells/ios/out
      # on the iPhone, in Safari: http://<linux-host>:8000/IWillDo.ipa → Download
      ```

   2. Turn Tailscale off and connect LocalDevVPN (only one VPN can be active).
   3. SideStore → My Apps → **+** → `IWillDo.ipa` → **Keep app extensions**.
   4. Disconnect LocalDevVPN and turn Tailscale back on.
4. **Sign in**: open IWillDo → **Sign in**. Authentik opens in a sheet (`ASWebAuthenticationSession`, callback scheme `com.idanreed.iwilldo`), and the session is kept in the Keychain.
5. **Check**: add a task with **+** and drag it past a day's header; add the IWillDo Today widget (read-only); share a link from Safari to IWillDo, then open the app: it is in the Inbox.
6. **Every 7 days**: LocalDevVPN on, SideStore → **Refresh All**, Tailscale back on. Otherwise a free-account app stops opening; refreshing keeps its data.

**Free Apple ID limits** ([CONFIRM] on the partner's phone):
- **3 active sideloaded apps**, SideStore included. SideStore + Idid + IWillDo uses all three.
- **10 App IDs per rolling 7 days.** IWillDo takes 3 (the app, the widget and the share extension) at a fresh install. If that is too many, the share extension can be dropped from `shells/ios/xtool.yml` (`docs/ios.md`).

## Desktop (NixOS, home-manager)

Two programs, both built by this repo's flake, running in process on one local replica per profile:

| Package | Binary | What |
|---|---|---|
| `iwilldo` | `iwilldo` | The TUI, and the CLI: `iwilldo add <capture>`, `iwilldo login`, `logout`, `sync`, `status`, `keys` (`docs/tui.md`) |
| `iwilldo-desktop` | `iwilldo-desktop` | The GUI (gpui, Wayland or X11, Vulkan), and `--quick-add`, the popup for a hotkey |

**Try it without installing:**

```sh
nix run github:IdanReed/iwilldo#iwilldo-desktop     # [CONFIRM] or git+https://<forgejo>/idan/iwilldo
nix run github:IdanReed/iwilldo#iwilldo
```

**Install it** in `nixos-de` (BBS, so it is an [APPROVAL] change there): add the repo as a flake input and the packages to home-manager. Then configure it with the flake's `homeManagerModules.default` (`hm-module.nix`), the home-manager module `programs.iwilldo`: it installs the packages, writes `~/.config/iwilldo/config.toml` (keymap, layout, theme, defaults) and binds the quick-add hotkey in sway or niri-flake when they are configured through home-manager (otherwise it writes include snippets). Options: `programs.iwilldo.{enable, package, desktopPackage, profile, settings, quickAdd.{enable, key, terminal, command}}`; `docs/tui.md` §Home-manager has the full example.

```nix
# flake.nix (nixos-de)
inputs.iwilldo.url = "github:IdanReed/iwilldo";     # [CONFIRM] the URL, as above

# a home-manager module
{ inputs, pkgs, ... }:
{
  imports = [ inputs.iwilldo.homeManagerModules.default ];   # package defaults to the flake's iwilldo
  programs.iwilldo = {
    enable = true;
    desktopPackage = inputs.iwilldo.packages.${pkgs.stdenv.hostPlatform.system}.iwilldo-desktop;
    quickAdd.enable = true;                          # Mod+Shift+A opens the GUI's --quick-add popup
  };
}
```

**Sign in:**
- In the GUI: Settings → **Sign in**. The browser opens Authentik. After sign-in it redirects to `http://127.0.0.1:<port>/callback`, a listener the app opened for this one sign-in (RFC 8252), and the tab says it can be closed.
- From the terminal: `iwilldo login` does the same; `iwilldo status` shows the account and the sync state.

The session is kept in the Secret Service keyring (`secret-tool`, attributes `application=iwilldo profile=<profile>`) when one is running, and otherwise in a 0600 file, `~/.local/state/iwilldo/<profile>/session.json`. Every process of a profile shares it.

**One replica per profile.** The TUI, the GUI and `iwilldo add` share `~/.local/share/iwilldo/<profile>/replica.db`, so a capture from the hotkey shows up in an open TUI or GUI at once, offline too. The profile is `--profile NAME`, else `$IWILLDO_PROFILE`, else `default`.

**Quick capture:**

```sh
iwilldo add Call the plumber @tomorrow #Home !r
```

Or bind the popup in the compositor yourself (`docs/desktop.md`; `quickAdd.enable` above does this for you):

```kdl
// niri: ~/.config/niri/config.kdl
binds {
    Mod+Shift+A { spawn "iwilldo-desktop" "--quick-add"; }
}
```

## Adding the partner

1. **An Authentik account.** If the partner has none yet: `headscale-vps/invite.sh <username> <email>` in BBS (BBS's own procedure). They already have one if they use Idid.
2. **The group.** In the Authentik admin UI: Directory → Groups → `iwilldo-users` → Users → **Add existing user** → their username. This is done once; no blueprint rewrites their groups (PLAN §11.5).
3. **The tailnet.** Tailscale on Headscale on their iPhone (already there for Idid).
4. **The app.** Install it on the iPhone and sign in ([iPhone](#iphone-sidestore)). Their first sync gives them an empty personal space.
5. **The shared space.** On any of idan's devices: Settings → the space's members → **Invite by username** → the partner's Authentik username. The invite binds at their next sign-in or sync, and the shared space appears on their phone with idan's tasks. From then on:
   - **Yours/All** filters a shared space by assignee;
   - assignee chips use each member's colour (Settings → profile: name and colour);
   - both can edit everything; only the space's owner manages members and deletes the space.

After the migration (`docs/deploy.md` step 3), Ido's spaces and memberships carry over as they were, so there is nothing to invite again. Ido's pending invites don't carry over: re-invite by username.

## Signing out, a lost device

- **Sign out** (Settings → Sign out) forgets the session **and wipes the device's replica**. The confirmation counts the unsynced changes that would be lost, so sync first.
- **A session that expired** (no sync for 90 days, or a revoked token) keeps the replica and its unsynced changes; the sync status says "Session expired · sign in again".
- **A lost device**: deactivating the person's Authentik account ends every session at its next refresh, within 5 minutes. Removing them from `iwilldo-users` alone does not (`docs/deploy.md` "First-login safety"). Agent tokens are separate and are revoked in Settings → Agent tokens.

## Claude Code

Claude Code reaches IWillDo through the `iwilldo` MCP server, with an agent token minted in Settings → **Agent tokens** (shown once). Wiring it up is part of the BBS change in `docs/deploy.md`: 1.11 during the review, optionally, and step 3 at the migration. The skill and the helpers are drafted in `deploy/claude-code/`.
